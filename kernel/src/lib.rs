//! TeX formulas as text cells or MathML, independent of an editor or transport.
//!
//! [`Kernel::document`] finds formulas in a source document and returns their
//! positions and shared layouts. [`Kernel::layout`] takes a formula directly,
//! for a consumer that already knows its math ranges.
//!
//! ```rust
//! use texinsitu::{Cells, Kernel, Layout, Mode};
//!
//! let mut kernel = Kernel::default();
//! let rendered = kernel.layout(r"x^2+\alpha", Mode::Inline, "", Cells::default()).unwrap();
//! let Layout::Inline(line) = &*rendered else { unreachable!() };
//! assert_eq!(line.segments[0].0, "x²+α");
//! ```
//!
//! This library ships with the Vim plugin and shares its version. The Rust
//! API may still change; other programs should use the JSON protocol
//! described in `kernel/README.md`.

mod engine;
mod glyph;
mod layout;
mod mathml;
mod row;
mod scan;
mod tex;
mod tree;

pub use engine::{Kernel, Layout, Mode, Rendered, Target};
pub use glyph::{Cells, Kind, Row};
pub use layout::Display;
pub use mathml::MathMl;
pub use row::Inline;
pub use scan::Formula;
