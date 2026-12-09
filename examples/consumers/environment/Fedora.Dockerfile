FROM fedora@sha256:43b29f65a41eb9c35e1cd5323e3bdf3b655c2357a9f4f1ff2f9c2798e5045d80
RUN dnf install -y python3 openssl binutils git-core \
    && dnf clean all \
    && git config --system --add safe.directory /work/git-cliff \
    && git config --system --add safe.directory /work/xh
WORKDIR /work
