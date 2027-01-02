FROM rust:1.95.0-trixie AS tools

RUN apt-get update && apt-get install -y --no-install-recommends protobuf-compiler libprotobuf-dev cmake


# Only for 'make test-server': one of the tests runs the script of the pages with Node.js
FROM node:24-trixie-slim AS node
COPY tests/ui/package.json tests/ui/package-lock.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund

FROM tools AS test
COPY --from=node /usr/local/bin/node /usr/local/bin/
# The folder of the sources is read-only there
COPY --from=node /node_modules /node_modules


FROM tools AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# The text of the guide
COPY tutorial ./tutorial
# "dev" is much faster to build, and has all checks
ARG PROFILE=release
ARG TARGETARCH
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target,id=perftracker-1-target-$TARGETARCH \
    cargo build --locked --profile $PROFILE -p perftracker-server \
    && cp target/$([ $PROFILE = release ] && echo release || echo debug)/perftracker-server /usr/local/bin/


# The paths, the volumes, the variables and the id of the user are the same as in the image of 0.5, so an installation
# can be upgraded
FROM debian:trixie-slim AS server

# psql and sqlite3 are for the command 'dbshell'
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl postgresql-client sqlite3 \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /usr/src/app/
COPY --from=builder /usr/local/bin/perftracker-server /usr/local/bin/
COPY config/perftracker.yaml /etc/perftracker.yaml
COPY static /usr/share/perftracker/static
COPY compose/perftracker_init compose/perftracker_init

# The named volumes mounted here inherit the ownership of these directories
RUN useradd --system --no-create-home --uid 999 perftracker \
    && mkdir -p static var /var/perftracker/artifacts \
    && chown perftracker static var /var/perftracker/artifacts

ENV PERFTRACKER_CONFIG=/etc/perftracker.yaml \
    STATIC_DIR=/usr/share/perftracker/static \
    STATIC_ROOT=/usr/src/app/static \
    ARTIFACTS_DIR=/var/perftracker/artifacts

USER perftracker
EXPOSE 8000
HEALTHCHECK --interval=15s --timeout=5s --start-period=30s --start-interval=2s CMD curl -fsS http://localhost:8000/readyz
CMD ["perftracker-server", "runserver", "0.0.0.0:8000"]


# A single container with SQLite to try perftracker: docker build --target demo
FROM server AS demo

USER root
COPY compose/demo compose/demo
RUN chown perftracker /var/perftracker
USER perftracker

VOLUME /var/perftracker
CMD ["sh", "compose/demo/run.sh"]


# The last stage is what is built by default
FROM server
