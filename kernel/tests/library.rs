//! Exercise only the public library API, without the JSON-lines executable.

use std::rc::Rc;
use texinsitu::{Cells, Kernel, Kind, Layout, Mode, Target};

fn text(layout: &Layout) -> String {
    match layout {
        Layout::Inline(line) => line
            .segments
            .iter()
            .map(|(text, _)| text.as_str())
            .collect(),
        Layout::Display(grid) => grid
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|(text, _)| text.as_str())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Layout::MathMl(math) => math.mathml.clone(),
    }
}

#[test]
fn a_consumer_can_render_a_formula_without_a_document_or_json() {
    let mut kernel = Kernel::default();
    let layout = kernel
        .layout(
            r"\state_a^2",
            Mode::Inline,
            r"\newcommand{\state}{\theta}",
            Cells::default(),
        )
        .unwrap();
    let Layout::Inline(line) = &*layout else {
        panic!("expected one row")
    };
    assert_eq!(
        line.segments,
        [
            ("θ".into(), Kind::Text),
            ("a".into(), Kind::Sub),
            ("²".into(), Kind::Text)
        ]
    );
    assert_eq!(line.width, 3);

    let grid = kernel
        .layout(r"\frac{a}{b}", Mode::Display, "", Cells::default())
        .unwrap();
    assert_eq!(text(&grid), "a\n─\nb");
    let inline = kernel
        .layout(r"\frac{a}{b}", Mode::Inline, "", Cells::default())
        .unwrap();
    assert_eq!(text(&inline), "a/b", "mode is part of the cache key");
}

#[test]
fn direct_and_document_consumers_share_layouts_but_keep_source_positions() {
    let mut kernel = Kernel::default();
    let source = "$x_a$";
    let direct = kernel
        .layout(source, Mode::Inline, "", Cells::default())
        .unwrap();
    let document = kernel.document(
        &format!("中文 {source} {source}"),
        "markdown",
        "",
        Cells::default(),
    );
    assert_eq!(document.len(), 2);
    for formula in &document {
        assert!(Rc::ptr_eq(&direct, &formula.layout));
        assert_eq!(formula.source.raw, source);
    }
    assert_eq!(document[0].source.first, [1, 8]);
    assert_eq!(document[1].source.first, [1, 14]);
    assert_eq!(document[0].source.last, [1, 13]);
}

#[test]
fn independent_consumers_restore_their_width_policy_on_each_call() {
    let mut narrow = Kernel::default();
    let mut wide = Kernel::default();
    let render = |kernel: &mut Kernel, wide| {
        kernel
            .layout(
                r"\frac{\alpha}{b}",
                Mode::Display,
                "",
                Cells {
                    wide,
                    ..Cells::default()
                },
            )
            .unwrap()
    };
    let first = render(&mut narrow, false);
    assert_eq!(text(&first), "α\n─\nb");
    assert_eq!(text(&render(&mut wide, true)), "α\n─\n b");
    // Use a different formula too: a cache hit alone cannot verify that the
    // narrower consumer restored the width policy before laying out new work.
    let next = narrow
        .layout(
            r"\frac{\alpha\beta}{b}",
            Mode::Display,
            "",
            Cells::default(),
        )
        .unwrap();
    assert_eq!(text(&next), "αβ\n──\n b");
    assert!(Rc::ptr_eq(&first, &render(&mut narrow, false)));
    let Layout::Display(grid) = &*render(&mut wide, true) else {
        panic!("expected a grid")
    };
    assert_eq!(grid.width, 2);
}

#[test]
fn unsupported_results_stay_source_and_definitions_can_repair_them() {
    let mut kernel = Kernel::default();
    let source = r"\fragment{q}";
    assert!(kernel
        .layout(
            source,
            Mode::Inline,
            r"\newcommand{\fragment}[1]{#2}",
            Cells::default()
        )
        .is_none());
    let repaired = kernel
        .layout(
            source,
            Mode::Inline,
            r"\newcommand{\fragment}[1]{#1^2}",
            Cells::default(),
        )
        .unwrap();
    assert_eq!(text(&repaired), "q²");
    assert!(kernel
        .layout(r"\input{file}", Mode::Display, "", Cells::default())
        .is_none());
}

#[test]
fn baseline_tracks_the_surviving_axis_not_the_middle_row() {
    let mut kernel = Kernel::default();
    for (source, axis) in [
        (r"\sqrt{\frac ab}", 2),
        (r"\overset{}{\frac ab}", 1),
        (r"\underset{}{x}", 0),
        (r"\sum_i", 0),
        (r"\sum^i", 1),
    ] {
        let layout = kernel
            .layout(source, Mode::Display, "", Cells::default())
            .unwrap();
        let Layout::Display(grid) = &*layout else {
            panic!("expected a grid")
        };
        assert_eq!(grid.baseline, axis, "{source}");
        assert!(grid.baseline < grid.rows.len());
    }
}

#[test]
fn cells_and_mathml_are_two_writers_over_one_cache() {
    let mut kernel = Kernel::default();
    let context = r"\newcommand{\state}{\theta}";
    let cells = text(
        &kernel
            .layout(r"\state_{g^2}", Mode::Inline, context, Cells::default())
            .unwrap(),
    );
    let math = text(
        &kernel
            .layout(r"\state_{g^2}", Mode::Inline, context, Target::MathMl)
            .unwrap(),
    );
    assert!(
        math.starts_with("<math") && math.contains("<mi>θ</mi>"),
        "{math}"
    );
    assert!(
        math.contains("<msub><mrow><mi>θ</mi></mrow><mrow><msup>"),
        "nesting is structure: {math}"
    );
    // The MathML entry does not replace the cell entry, nor the other way.
    let again = text(
        &kernel
            .layout(r"\state_{g^2}", Mode::Inline, context, Cells::default())
            .unwrap(),
    );
    assert_eq!(cells, again);
    let display = text(
        &kernel
            .layout(r"\frac ab", Mode::Display, "", Target::MathMl)
            .unwrap(),
    );
    assert!(display.contains(r#"display="block""#) && display.contains("<mfrac>"));
}
