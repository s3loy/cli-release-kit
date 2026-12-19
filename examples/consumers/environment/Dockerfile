FROM python@sha256:34386ef0cb081344d7ec1c103ba398e6e9f64e9ab3a1509accc92a4e24a07258 AS python_runtime
FROM rust@sha256:5e2214abe154fe26e39f64488952e5c991eeed1d6d6da7cc8381ae83927f0cfc
COPY --from=python_runtime /usr/local/ /usr/local/
RUN ldconfig \
    && python3 --version && python3 -c 'import ssl, bz2, lzma, sqlite3, tomllib; print(ssl.OPENSSL_VERSION)' \
    && rustc --version && pkg-config --modversion openssl \
    && openssl version && readelf --version && ldd --version \
    && git config --system --add safe.directory /work/git-cliff \
    && git config --system --add safe.directory /work/xh
ENV OPENSSL_NO_VENDOR=1
ENV CARGO_BUILD_JOBS=2
WORKDIR /work
