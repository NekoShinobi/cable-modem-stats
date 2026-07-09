set dotenv-load := true

_default:
    @just --list

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

lint:
    cargo clippy --all-targets --all-features -- -D warnings

test:
    cargo test --all-targets --all-features

check: fmt-check lint test

run *args:
    cargo run -- {{args}}

build:
    cargo build --release

compose-config:
    docker compose -f compose.yml config

compose-dev-config:
    docker compose -f compose.dev.yml config

compose-up:
    docker compose -f compose.yml up -d

compose-dev:
    docker compose -f compose.dev.yml up --build

compose-down:
    docker compose -f compose.yml down

compose-dev-down:
    docker compose -f compose.dev.yml down

docker-build:
    docker build -t cable-modem-stats:local .
