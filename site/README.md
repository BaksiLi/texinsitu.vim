# Playground

Live at [texinsitu.baksili.codes](https://texinsitu.baksili.codes).

One formula, drawn twice by the same kernel: as the text cells Vim shows and
as MathML for the browser. Click the formula in the Vim pane to see its source
in place, as when Vim's cursor enters it. **Mono** shows how the plugin marks
scripts without colour. Broken or unsupported input stays source.

The teal, ink and paper are shared with Onesimus and WebPreview. The Vim pane
uses the colours the plugin derives from Gruvbox.

Specimens have fixed links, such as `index.html#radical`. **Copy link** puts any
other formula in the URL fragment, which browsers do not send to the server.

## Build

With rustup and Python 3, from the repository root:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.105 --locked
python3 site/build.py
```

The result is one file, `site/target/index.html`. Open it from disk or host it
anywhere. It makes no network requests. Keep the CLI version in step with
`site/Cargo.toml`.

## Test

With Playwright and its browsers installed:

```sh
cargo build --release --locked --manifest-path kernel/Cargo.toml
python3 site/test.py chromium webkit firefox
```

The test compares the page with the native kernel in both styles, opens shared
links, and checks that broken input recovers.
