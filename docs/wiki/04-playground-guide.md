# Playground guide

The Playground is a local web interface for trying ALR features. Its documented entry point is the `playground` CLI command. The Playground guide in the repository describes typed decisions, games, database and vector views, vision, routing, and the CSV workbench. The exact available views can vary by build and configuration.

![Typed decisions in the Playground](../../static/playground-playground-en.png)

*Existing English-language Playground capture. It shows the typed-decision form and its result area; a screenshot is not evidence that a request was executed.*

![Existing Playground tour](../../static/alr-playground-tour.gif)

*Repository-provided animated tour. Some demo panels are simulations or dry runs, as noted below.*

## Launch locally

```sh
cargo run --release -p alr-cli -- playground --port 3000
```

Then open `http://localhost:3000` in a browser. Follow [Installation](../installation.md) for local credentials and authentication details.

## Explore the interface

Repository docs describe these areas:

- **Typed decisions** — try Choice, Noul, and Score presets, or provide a request.
- **Learning Lab** — inspect the learning workflow and candidate evaluation.
- **Games** — interact with the included game demonstrations.
- **Database and memory views** — inspect supported local and vector-backed data paths.
- **Vision and attributes** — explore perception-oriented demonstrations.
- **CSV workbench and domain tools** — try data-oriented workflows documented by the Playground.
- **API documentation** — browse the available route reference from the interface where enabled.

For the full existing catalog, see [Playground documentation](../playground.md), [demo README](../../README_DEMOS.md), and [API reference](../api-reference.md).

## Demo versus real integration

A visible control does not imply a live connection to an external account, browser, microphone, operating system, or production service. The existing Playground guide states that:

- Web QA examples use a simulated DOM.
- Keyboard and mouse demonstrations use dry-run mode.
- Geocoding and microphone access have separate requirements.
- Standalone app deployment is a separate operation.
- The Playground decision path uses the ALR Rust runtime; the optional teacher adapter is separate.

Always confirm the implementation and configuration before describing a demo as live. Do not enter customer data, credentials, or confidential records into public screenshots.

## Local verification commands

The repository documents these commands for local Playground checks:

```sh
cargo run -p alr-cli -- playground-test
cargo test -p alr-cli --test kit_jev_100_tests
python scripts/check_playground_local.py target/debug/alr
```

These are instructions only; they have not been run as part of writing this wiki. The optional browser check and its requirements are described in [Playground documentation](../playground.md).

## More screenshots and guides

- [Playground overview screenshot](../../static/playground-hero.png)
- [Playground training tutorial screenshot](../../static/playground-training-tutorial.png)
- [Additional visual demo catalog](../../README_DEMOS.md#-guia-visual-do-playground-universal-do-alr)
