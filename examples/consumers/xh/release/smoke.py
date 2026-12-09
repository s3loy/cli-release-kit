"""Prove the packaged executable uses OS OpenSSL and verifies local HTTPS."""
import http.server
import json
import os
from pathlib import Path
import re
import ssl
import subprocess
import tempfile
import threading

binary = Path(os.environ["KIT_BINARY"])
version = subprocess.check_output([str(binary), "--version"], text=True)
assert "+native-tls" in version and "-rustls" in version, version
needed = subprocess.check_output(["readelf", "-d", str(binary)], text=True)
for library in ["libssl.so.3", "libcrypto.so.3"]:
    assert f"Shared library: [{library}]" in needed, needed
linkage = subprocess.check_output(["ldd", str(binary)], text=True)
assert "not found" not in linkage, linkage
resolved = {}
for library in ["libssl.so.3", "libcrypto.so.3"]:
    match = re.search(re.escape(library) + r" => (/\S+)", linkage)
    assert match and match[1].startswith(("/lib/", "/lib64/", "/usr/lib/", "/usr/lib64/")), linkage
    resolved[library] = match[1]

class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_POST(self):
        incoming = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        response = json.dumps({"ok": True, "answer": incoming["answer"]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(response)))
        self.end_headers()
        self.wfile.write(response)

    def log_message(self, *_args):
        pass

def request(server, scheme, certificate=None, *, trusted=True):
    command = [str(binary), "--ignore-stdin", "--pretty=none", "--print=b", "--check-status"]
    if certificate:
        command += ["--verify", str(certificate)]
    command += ["POST", f"{scheme}://localhost:{server.server_port}/echo", "answer:=42"]
    result = subprocess.run(command, text=True, capture_output=True, timeout=30)
    if trusted:
        assert result.returncode == 0, result.stderr
        assert json.loads(result.stdout) == {"ok": True, "answer": 42}, result.stdout
    else:
        assert result.returncode != 0 and "certificate" in result.stderr.lower(), result.stderr

with tempfile.TemporaryDirectory(prefix="xh-system-tls-") as temporary:
    root = Path(temporary)
    certificate, key = root / "local-ca.pem", root / "local-key.pem"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-sha256", "-nodes",
                    "-days", "1", "-subj", "/CN=localhost",
                    "-addext", "subjectAltName=DNS:localhost,IP:127.0.0.1",
                    "-addext", "basicConstraints=critical,CA:TRUE",
                    "-keyout", str(key), "-out", str(certificate)],
                   check=True, capture_output=True)
    servers, threads = [], []
    try:
        for scheme in ["http", "https"]:
            server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
            if scheme == "https":
                context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                context.load_cert_chain(str(certificate), str(key))
                server.socket = context.wrap_socket(server.socket, server_side=True)
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            servers.append(server)
            threads.append(thread)
            request(server, scheme, certificate if scheme == "https" else None)
            if scheme == "https":
                request(server, scheme, trusted=False)
    finally:
        for server in servers:
            server.shutdown()
            server.server_close()
        for thread in threads:
            thread.join(timeout=5)
print(json.dumps({"http_json_post": True, "https_trusted_local_ca": True,
                  "https_untrusted_ca_rejected": True, "os_openssl": resolved,
                  "version": version.strip()}))
