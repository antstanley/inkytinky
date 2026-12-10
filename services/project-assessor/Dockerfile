# Arm64 AWS Lambda Container MicroVM for Stage-2 Inkling Project Assessment (git + nanus v0.1.0).
ARG NANUS_REPO="https://github.com/antstanley/nanus.git"
ARG NANUS_REF="v0.1.0"
ARG NANUS_COMMIT="81f2788105f51dd0d0231e567a2f23ae67e955ba"
ARG NANUS_RUST_TOOLCHAIN="1.98"

# Stage 1: Build the standalone `nanus` CLI binary on the exact Lambda AL2023 arm64 ABI.
FROM public.ecr.aws/lambda/python:3.12-arm64 AS nanus-builder

ARG NANUS_REPO
ARG NANUS_REF
ARG NANUS_COMMIT
ARG NANUS_RUST_TOOLCHAIN

RUN dnf install -y git gcc gcc-c++ cmake make perl ca-certificates tar gzip && dnf clean all

ENV RUSTUP_HOME="/usr/local/rustup"
ENV CARGO_HOME="/usr/local/cargo"
ENV PATH="/usr/local/cargo/bin:${PATH}"

RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${NANUS_RUST_TOOLCHAIN}"

WORKDIR /build/nanus
RUN git init . \
    && git remote add origin "${NANUS_REPO}" \
    && git fetch --depth 1 origin "${NANUS_COMMIT}" \
    && git checkout --detach "${NANUS_COMMIT}" \
    && test "$(git rev-parse HEAD)" = "${NANUS_COMMIT}" \
    && cargo build --release --locked -p nanus-cli \
    && strip target/release/nanus \
    && /build/nanus/target/release/nanus --version

# Stage 2: Minimal arm64 Lambda runtime image with git, Python handler, and compiled nanus binary.
FROM public.ecr.aws/lambda/python:3.12-arm64

ARG NANUS_REF
ARG NANUS_COMMIT

# Install git and TLS roots for hardened shallow clones inside /tmp.
RUN dnf install -y git ca-certificates && dnf clean all

COPY --from=nanus-builder /build/nanus/target/release/nanus /usr/local/bin/nanus
RUN chmod 0755 /usr/local/bin/nanus && /usr/local/bin/nanus --version

COPY services/project-assessor/requirements.txt ${LAMBDA_TASK_ROOT}/requirements.txt
RUN pip install --no-cache-dir -r ${LAMBDA_TASK_ROOT}/requirements.txt

COPY config/project-taxonomy.json ${LAMBDA_TASK_ROOT}/config/project-taxonomy.json
COPY config/project-page-template.md ${LAMBDA_TASK_ROOT}/config/project-page-template.md
COPY services/project-assessor/assessor ${LAMBDA_TASK_ROOT}/assessor

ENV PYTHONPATH="${LAMBDA_TASK_ROOT}"
ENV NANUS_VERSION="${NANUS_REF}"
ENV NANUS_COMMIT="${NANUS_COMMIT}"
ENV NANUS_BIN="/usr/local/bin/nanus"
ENV NANUS_PROVIDER="anthropic"
ENV NANUS_MODEL="claude-sonnet-4-20250514"
ENV NANUS_CONTEXT_MODE="managed"
ENV NANUS_STREAM_USAGE="true"

CMD ["assessor.handler.lambda_handler"]
