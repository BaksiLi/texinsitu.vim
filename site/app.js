const el = id => document.getElementById(id);
const specimens = [
  ["Integral", String.raw`\int_0^1 x^n\,dx=\frac{1}{n+1}`, true,
   "Inline fits the limits and the fraction on one line."],
  ["Radical", String.raw`\left\lfloor\sqrt{\varepsilon/e_1}\right\rfloor`, true,
   "The roof covers the whole quotient."],
  ["Scripts", String.raw`V_g^2,\quad V^2_g,\quad V_{g^2}`, false,
   "The first two square V. The last squares only g."],
  ["Exponent", String.raw`e^{-x^2/2}`, false,
   "Parentheses keep the division in the exponent, even in mono."],
  ["Matrix", String.raw`A=\begin{pmatrix}1&\frac12\\a&b\end{pmatrix}`, true,
   "A matrix needs its rows. Inline shows the source instead."],
  ["Circuit", String.raw`\omega_0=\frac1{\sqrt{LC}},\qquad Z=\sqrt{\frac LC}`, true,
   "A root inside a fraction, and a fraction inside a root."],
].map(([name, tex, display, note]) => ({name, tex, display, note, hash: "#" + name.toLowerCase()}));

wasm_bindgen.initSync({module: Uint8Array.from(atob("WASM_BYTES"), c => c.charCodeAt(0))});
const layout = (tex, display) => JSON.parse(wasm_bindgen.render(tex, display));
const source = el("tex");
const cells = el("cells");
const typeset = el("typeset");
let display = true;
let inside = false; // The cursor is in the formula, so Vim shows its source.
let text = "";
let mathml = "";

function write(node, grid) {
  node.replaceChildren();
  (grid.rows || [grid.segments]).forEach((row, i) => {
    if (i) node.append("\n");
    for (const [text, kind] of row) {
      const span = document.createElement("span");
      span.className = kind;
      span.textContent = text;
      node.append(span);
    }
  });
}

function render() {
  el("manual").hidden = true;
  el("status").textContent = "The kernel runs in this page. Your formulas stay here.";
  const tex = source.value.trim();
  const {cells: grid, math} = tex ? layout(tex, display) : {};
  const specimen = specimens.find(s => s.tex === tex);
  for (const s of specimens) s.link.ariaCurrent = s === specimen ? "true" : null;
  el("display").ariaPressed = String(display);
  el("inline").ariaPressed = String(!display);
  el("note").textContent = specimen?.note || "";

  const fallback = tex ? "Showing the source" : "";
  // Broken input shows its source too, as it does in Vim.
  const raw = inside || !grid;
  cells.classList.toggle("raw", raw);
  if (raw) cells.textContent = display ? `\\[\n ${tex}\n\\]` : `$${tex}$`;
  else write(cells, grid);
  cells.disabled = !grid;
  el("buffer").classList.toggle("display", display);
  el("before").textContent = grid ? "Click" : "";
  el("after").textContent = !grid ? "" : inside ? "to render it again." : "to edit its source.";
  const rows = grid?.rows?.length || 1;
  el("size").textContent = grid ? `${grid.width} × ${rows} cells` : fallback;
  text = grid ? (grid.rows || [grid.segments]).map(row => row.map(s => s[0]).join("")).join("\n") : "";
  mathml = math?.mathml || "";
  typeset.classList.toggle("raw", !mathml);
  if (mathml) typeset.innerHTML = mathml; // Only the kernel writes markup.
  else typeset.textContent = tex;
  el("format").textContent = mathml ? "MathML, drawn by your browser" : fallback;
  el("copyCells").disabled = !grid;
  el("copyMath").disabled = !mathml;
  el("copyLink").disabled = !tex;
}

function show(tex, block) {
  inside = false;
  source.value = tex;
  display = block;
  render();
}

// A specimen links by name. Any other formula travels in the fragment, which
// browsers never send to the server.
function link() {
  const tex = source.value.trim();
  const specimen = specimens.find(s => s.tex === tex && s.display === display);
  return specimen ? specimen.hash
    : "#" + new URLSearchParams({[display ? "display" : "inline"]: tex});
}
function follow() {
  const specimen = specimens.find(s => s.hash === location.hash);
  if (specimen) return show(specimen.tex, specimen.display);
  const shared = new URLSearchParams(location.hash.slice(1));
  if (shared.has("display")) show(shared.get("display"), true);
  else if (shared.has("inline")) show(shared.get("inline"), false);
  else show(specimens[0].tex, specimens[0].display);
}

for (const s of specimens) {
  s.link = document.createElement("a");
  s.link.href = s.hash;
  // Choosing the current specimen again restores it without a hashchange.
  s.link.onclick = () => show(s.tex, s.display);
  const name = document.createElement("span");
  name.className = "name";
  name.textContent = s.name;
  const preview = document.createElement("code");
  preview.ariaHidden = "true";
  // A matrix has no inline form, so its rows stand in small.
  const inline = layout(s.tex, false).cells;
  preview.classList.toggle("rows", !inline);
  write(preview, inline || layout(s.tex, true).cells);
  s.link.append(name, preview);
  const item = document.createElement("li");
  item.append(s.link);
  document.querySelector("ol").append(item);
}

source.oninput = () => { inside = false; render(); };
cells.onclick = () => {
  inside = !inside;
  render();
  // On a touch screen the keyboard would cover the pane.
  if (inside && matchMedia("(pointer: fine)").matches) source.focus();
};
el("display").onclick = () => { display = true; render(); };
el("inline").onclick = () => { display = false; render(); };
el("mono").onclick = event => {
  event.currentTarget.ariaPressed = String(cells.classList.toggle("mono"));
};
async function copy(text, label) {
  el("manual").hidden = true;
  try {
    await navigator.clipboard.writeText(text);
    el("status").textContent = label + " copied.";
  } catch {
    el("status").textContent = "Select and copy:";
    el("manual").hidden = false;
    el("manual").value = text;
    el("manual").select();
  }
}
el("copyCells").onclick = () => copy(text, "Text");
el("copyMath").onclick = () => copy(mathml, "MathML");
el("copyLink").onclick = () => copy(new URL(link(), location.href).href, "Link");
window.onhashchange = follow;
follow();
