FROM docker@sha256:9ba8e32bfc35a2c7ae2feb1e3241b2778ae21dee80f4dcd31d04e1cfdea86ea2 AS docker_client
FROM python@sha256:34386ef0cb081344d7ec1c103ba398e6e9f64e9ab3a1509accc92a4e24a07258 AS python_runtime
FROM rust@sha256:5e2214abe154fe26e39f64488952e5c991eeed1d6d6da7cc8381ae83927f0cfc
COPY --from=python_runtime /usr/local/ /usr/local/
COPY --from=docker_client /usr/local/bin/docker /usr/local/bin/docker
RUN ldconfig \
    && sed -i 's|http://|https://|g' /etc/apt/sources.list.d/debian.sources \
    && apt-get -o Acquire::Retries=3 update \
    && apt-get install -y --no-install-recommends libarchive-tools zstd rpm \
    && rm -rf /var/lib/apt/lists/* \
    && python3 --version && python3 -c 'import ssl, bz2, lzma, sqlite3, tomllib; print(ssl.OPENSSL_VERSION)' \
    && rustc --version && pkg-config --modversion openssl \
    && docker --version \
    && git config --system --add safe.directory /work/git-cliff \
    && git config --system --add safe.directory /work/xh
ENV OPENSSL_NO_VENDOR=1
ENV CARGO_BUILD_JOBS=2
WORKDIR /work
