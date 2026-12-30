//! The resident TeXinsitu renderer: one JSON request per line in, one reply
//! per line out, in order. `kernel/README.md` describes the protocol.
//!
//! Layouts depend only on a formula's source, whether it is displayed and the
//! definitions in scope, so each is kept until it changes and an edit lays out
//! only the formulas it touched.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::rc::Rc;
use texinsitu::{Cells, Kernel, Layout, Mode, Rendered, Target};

/// Raised only when an existing consumer would have to change.
const PROTOCOL: u32 = 1;

/// Either a document to find formulas in, or formulas already found.
#[derive(Deserialize)]
#[serde(
    untagged,
    expecting = "a request needs `lines` and `filetype`, or `math`"
)]
enum Source {
    Document {
        lines: Vec<String>,
        filetype: String,
    },
    Math {
        math: Vec<Math>,
    },
}

#[derive(Deserialize)]
struct Math {
    tex: String,
    #[serde(default)]
    display: bool,
}

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    id: Value,
    #[serde(flatten)]
    source: Source,
    #[serde(default)]
    context: String,
    #[serde(default)]
    cells: Cells,
    #[serde(default)]
    output: Output,
}

/// Text cells (the default), or MathML for a consumer with a math engine.
#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Output {
    #[default]
    Cells,
    MathMl,
}

#[derive(Serialize)]
struct Reply {
    id: Value,
    #[serde(flatten)]
    result: Outcome,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Formulas(Vec<Rendered>),
    /// One per formula asked for; null where its source should stay visible.
    Layouts(Vec<Option<Rc<Layout>>>),
    Error(String),
}

fn reply(kernel: &mut Kernel, line: &[u8]) -> Reply {
    match serde_json::from_slice::<Request>(line) {
        Ok(Request {
            id,
            source,
            context,
            cells,
            output,
        }) => {
            let target = match output {
                Output::Cells => Target::Cells(cells),
                Output::MathMl => Target::MathMl,
            };
            Reply {
                id,
                result: match source {
                    Source::Document { lines, filetype } => Outcome::Formulas(kernel.document(
                        &lines.join("\n"),
                        &filetype,
                        &context,
                        target,
                    )),
                    Source::Math { math } => Outcome::Layouts(
                        math.iter()
                            .map(|Math { tex, display }| {
                                let mode = if *display {
                                    Mode::Display
                                } else {
                                    Mode::Inline
                                };
                                kernel.layout(tex, mode, &context, target.clone())
                            })
                            .collect(),
                    ),
                },
            }
        }
        // A consumer waits for each reply, so a bad request gets one too.
        Err(error) => Reply {
            id: serde_json::from_slice::<Value>(line).map_or(Value::Null, |v| v["id"].clone()),
            result: Outcome::Error(error.to_string()),
        },
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!(
            "texinsitu {} protocol {PROTOCOL}",
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    let mut kernel = Kernel::default();
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().split(b'\n') {
        let Ok(line) = line else { break };
        let reply = reply(&mut kernel, &line);
        let sent = serde_json::to_writer(&mut out, &reply).is_ok() && writeln!(out).is_ok();
        if !sent || out.flush().is_err() {
            break; // The consumer has gone.
        }
    }
}
