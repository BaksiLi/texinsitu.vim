//! The playground renders the same formula through both kernel targets.
use std::cell::RefCell;
use texinsitu::{Cells, Kernel, Mode, Target};
use wasm_bindgen::prelude::*;

thread_local! {
    static KERNEL: RefCell<Kernel> = RefCell::new(Kernel::default());
}

#[wasm_bindgen]
pub fn render(source: &str, display: bool) -> String {
    let mode = if display { Mode::Display } else { Mode::Inline };
    let cells = Cells {
        script_letters: true,
        ..Cells::default()
    };
    KERNEL.with_borrow_mut(|kernel| {
        let cells = kernel.layout(source, mode, "", cells);
        let math = kernel.layout(source, mode, "", Target::MathMl);
        serde_json::json!({ "cells": cells, "math": math }).to_string()
    })
}
