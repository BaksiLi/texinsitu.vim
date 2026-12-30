"""Build a single HTML file that also works directly from disk."""
import base64
import os
from pathlib import Path
import subprocess

site = Path(__file__).resolve().parent
target = site / "target"
glue = target / "glue"
# Rust embeds paths at panic sites. Keep workstation paths out of the download.
cargo = Path(os.getenv("CARGO_HOME", Path.home() / ".cargo"))
flags = [
    f"--remap-path-prefix={site.parent}=texinsitu",
    f"--remap-path-prefix={cargo}=cargo",
    f"--remap-path-prefix={cargo.resolve()}=cargo",
]
subprocess.run(
    ["cargo", "build", "--release", "--locked", "--target-dir", target,
     "--target", "wasm32-unknown-unknown"],
    cwd=site, env=dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags)), check=True,
)
subprocess.run(
    ["wasm-bindgen", "--target", "no-modules", "--no-typescript", "--out-dir", glue,
     "--out-name", "kernel", target / "wasm32-unknown-unknown/release/texinsitu_site.wasm"],
    check=True,
)
page = (site / "index.html").read_text(encoding="utf-8")
for name in ("style.css", "app.js", "kernel.js"):
    folder = glue if name == "kernel.js" else site
    page = page.replace("/* " + name + " */", (folder / name).read_text(encoding="utf-8"))
for font in (site / "fonts").glob("*.woff2"):
    data = base64.b64encode(font.read_bytes()).decode()
    page = page.replace(f"url(fonts/{font.name})", f"url(data:font/woff2;base64,{data})")
wasm = base64.b64encode((glue / "kernel_bg.wasm").read_bytes()).decode()
output = target / "index.html"
output.write_text(page.replace("WASM_BYTES", wasm), encoding="utf-8")
print(output)
