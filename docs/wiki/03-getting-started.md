# Getting started

This path builds the CLI with the minimal feature profile, then runs a checked-in decision example. It does not require a hosted model or a running web server.

## Requirements

- Git.
- A stable Rust toolchain with Cargo. On Windows, install the C++ build tools requested by rustup.
- Network access for the first dependency download.

## Install from source

From a terminal:

```sh
git clone --depth 1 https://github.com/dilneiss/alr.git
cd alr
cargo install --locked --path crates/alr-cli --bin alr --no-default-features --debug
```

The README notes that the first build downloads dependencies and can take a few minutes. Remove `--debug` for an optimized installation build.

## Run a first decision

```sh
alr decisions --input examples/decisions/support_refund_escalation.json
```

The example demonstrates Choice, Noul, Score, citations, and abstention. Read the response status and evidence, not only the predicted label. In the checked-in example, an unresolved amount comparison is deliberately left UNKNOWN; application code or a reviewer should handle that condition.

To run from the repository without installing the binary:

```sh
cargo run --locked -p alr-cli --no-default-features --bin alr -- decisions --input examples/decisions/support_refund_escalation.json
```

## Start the web Playground

From the repository root:

```sh
cargo run --release -p alr-cli -- playground --port 3000
```

Open `http://localhost:3000`. The repository's installation guide documents Playground password behavior and the API key configuration. Set secrets in a local ignored `.env` or the process environment; do not put real credentials in examples, screenshots, issues, or commits.

## Optional services

Some features have additional requirements:

- **Qdrant** is optional infrastructure for vector memory. Follow [Qdrant documentation](../qdrant.md) and the service's readiness checks before relying on it.
- **Semantic ONNX** is an optional backend. The minimal profile does not require ONNX.
- **Browser checks** require a compatible Chromium installation and may need `CHROME_PATH`.
- **Docker** is useful for the documented service stack but is not required for the CLI example above.

## Choose the right path

| Goal | Starting point |
| --- | --- |
| Evaluate a JSON case once | `alr decisions --input <file>` |
| Explore the local web interface | `cargo run --release -p alr-cli -- playground --port 3000` |
| Integrate an HTTP backend | [API documentation](05-decisions-and-apis.md) |
| Give an agent an MCP tool | [MCP documentation](../decisions/README.md) |
| Deploy a headless service | [Production runtime](../production-runtime.md) |

## Troubleshooting the first build

- If the `alr` command is missing, open a new terminal and check Cargo's bin directory is on PATH.
- If the build fails, capture the first compiler error and toolchain versions before changing dependencies.
- If a feature cannot be found, verify whether it belongs to the minimal or full feature profile.
- Do not upload `.env` or build outputs when reporting an issue.

More setup paths are available in [Installation, credentials, and updates](../installation.md) and the [three-minute quickstart](../quickstart-3-minutes.md).
