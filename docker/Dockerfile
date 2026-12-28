# The fake card and the clients it is tried against, in one container: pcscd, the vpcd reader driver, the card
# and the battery. Build from the repository root; `cardkit` is a named context holding a cardkit checkout:
#
#   docker build -f docker/Dockerfile --build-context cardkit=../cardkit -t fakecard .

FROM rust:1.85-slim-bookworm AS card
ARG FEATURES=""
WORKDIR /src
COPY --from=cardkit Cargo.toml cardkit/
COPY --from=cardkit crates cardkit/crates
COPY Cargo.toml Cargo.lock fakecard/
COPY src fakecard/src
RUN cargo build --release --locked --manifest-path fakecard/Cargo.toml --features "$FEATURES"

FROM golang:1.26.10
RUN apt-get update && apt-get install -y --no-install-recommends \
    pcscd vsmartcard-vpcd opensc opensc-pkcs11 yubico-piv-tool ykcs11 openssl \
    libpcsclite-dev swig python3-venv python3-dev
RUN python3 -m venv /opt/ykman && /opt/ykman/bin/pip install --no-cache-dir yubikey-manager==5.7.1
WORKDIR /opt/pivgo
COPY docker/pivgo/main.go .
RUN go mod init pivtest && go get github.com/go-piv/piv-go/v2/piv@v2.7.0 && go build -o /usr/local/bin/pivgo .
COPY --from=card /src/fakecard/target/release/fakecard /usr/local/bin/fakecard
COPY docker/battery.sh /usr/local/bin/battery
RUN chmod +x /usr/local/bin/battery
ENTRYPOINT ["/usr/local/bin/battery"]
