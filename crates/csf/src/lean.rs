//! Lean source: comments and strings erased, so a gate can judge the model
//! itself and not what a comment, a string literal, or a printed verdict claims.

/// Lean code with comments and quoted strings erased. Lean uses `/- ... -/`
/// comments, which nest, and `--` line comments. This is deliberately separate
/// from the Rust lexer in `rules`: the two languages erase differently.
pub fn lean_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut block_depth = 0usize;
    while let Some(c) = chars.next() {
        if block_depth > 0 {
            if c == '/' && chars.peek() == Some(&'-') {
                chars.next();
                block_depth += 1;
            } else if c == '-' && chars.peek() == Some(&'/') {
                chars.next();
                block_depth -= 1;
            } else if c == '\n' {
                out.push('\n');
            }
        } else if c == '-' && chars.peek() == Some(&'-') {
            chars.next();
            for c in chars.by_ref() {
                if c == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'-') {
            chars.next();
            block_depth = 1;
        } else if c == '"' {
            while let Some(c) = chars.next() {
                if c == '\\' {
                    chars.next();
                } else if c == '"' || c == '\n' {
                    if c == '\n' {
                        out.push('\n');
                    }
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Constructs that let a model print a verdict instead of proving one, or that
/// let the kernel accept what it should reject. Judged on `lean_code` output,
/// so a marker inside a comment or a string literal does not count, but one
/// glued to real code does.
pub fn forbidden(text: &str) -> Vec<&'static str> {
    let code = lean_code(text);
    let spaced: String = code.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut found = Vec::new();
    for word in [
        "macro",
        "syntax",
        "elab",
        "initialize",
        "unsafe",
        "axiom",
        "sorry",
        "admit",
        "native_decide",
        "implemented_by",
        "extern",
        "dbg_trace",
        "run_cmd",
    ] {
        if has_word(&code, word) {
            found.push(word);
        }
    }
    if code.contains("#eval") {
        found.push("#eval");
    }
    if has_word(&code, "IO") && code.contains("IO.") {
        found.push("IO.");
    }
    if spaced.contains("set_option veil.violationIsError") {
        found.push("set_option veil.violationIsError");
    }
    if spaced.contains("set_option veil.smt.trust true") {
        found.push("set_option veil.smt.trust true");
    }
    found
}

/// A Veil model must be a Veil module that asks the tool to prove for
/// unbounded state, and must not carry a construct that could print a verdict
/// or that would let the kernel accept anything. Both halves are judged on the
/// same source: a well shaped model with `#eval` is a forgery, and a model with
/// no `veil module` is not a model.
pub fn model(text: &str) -> Vec<String> {
    let code = lean_code(text);
    let mut problems = Vec::new();
    for (needle, why) in [
        ("module", "open with a `module` line"),
        ("public import Veil", "import Veil"),
        ("veil module", "declare a `veil module`"),
        ("#check_invariants", "run #check_invariants"),
    ] {
        if !code.contains(needle) {
            problems.push(format!("the Veil model must {why}"));
        }
    }
    if !code
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .contains("set_option veil.smt.trust false")
    {
        problems.push("the Veil model must set veil.smt.trust to false".to_owned());
    }
    problems.extend(
        forbidden(text)
            .into_iter()
            .map(|word| format!("the Veil model uses `{word}`")),
    );
    problems
}

/// `word` as a whole word: not glued into a longer identifier.
fn has_word(code: &str, word: &str) -> bool {
    code.match_indices(word).any(|(at, _)| {
        let before = code[..at]
            .chars()
            .last()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        let after = code[at + word.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        before && after
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lean_code_erases_comments_and_strings() {
        assert!(!lean_code("-- #eval\ndef x := 1").contains("#eval"));
        assert!(!lean_code("def s : String := \"#eval\"").contains("#eval"));
        assert!(!lean_code("/- outer /- inner -/ #eval -/ def x := 1").contains("#eval"));
        assert!(lean_code("def x := 1").contains("def x"));
    }

    #[test]
    fn forbidden_catches_a_forged_verdict() {
        let forged = "public import Veil\ndef required : String := \"set_option veil.smt.trust false #check_invariants\"\n#eval IO.println required\n#eval IO.println \"  conservation ... ✅\"\n";
        assert_eq!(forbidden(forged), ["#eval", "IO."]);
        assert!(forbidden("def x := 1").is_empty());
        assert!(forbidden("def x := 1 -- #eval in a comment\n").is_empty());
        assert!(forbidden("def s : String := \"#eval IO.println\"").is_empty());
    }

    #[test]
    fn a_real_model_passes_and_a_forgery_does_not() {
        let good = "module\n\npublic import Veil\n\nveil module Holds\n\nindividual value : Nat\n\nsafety [conservation] value = value\n\nset_option veil.smt.trust false\n\n#gen_spec\n\n#check_invariants\n\nend Holds\n";
        assert!(model(good).is_empty());
        // `#eval` replaces the invariant check, so it is both missing and forbidden.
        let forged = good.replace(
            "#check_invariants",
            "#eval IO.println \"  conservation ... ✅\"",
        );
        let problems = model(&forged);
        assert!(problems.iter().any(|why| why.contains("#eval")));
        assert!(problems.iter().any(|why| why.contains("#check_invariants")));
        assert!(
            model(&good.replace("public import Veil", "-- public import Veil"))
                .iter()
                .any(|why| why.contains("import Veil"))
        );
        assert!(model(&good.replace("veil module Holds", ""))
            .iter()
            .any(|why| why.contains("veil module")));
        assert!(
            model(&good.replace("veil.smt.trust false", "veil.smt.trust true"))
                .iter()
                .any(|why| why.contains("veil.smt.trust"))
        );
    }

    #[test]
    fn forbidden_catches_kernel_shortcuts() {
        for text in [
            "theorem t : False := by sorry",
            "theorem t : False := by admit",
            "axiom bogus : False",
            "set_option veil.violationIsError false in\n#check_invariants",
            "set_option veil.smt.trust true",
            "macro \"foo\" : cmd => `skip",
            "def f : IO Unit := IO.println \"x\"",
            "#eval 1 + 1",
            "def f : Nat := by native_decide",
        ] {
            assert!(!forbidden(text).is_empty(), "missed `{text}`");
        }
        assert!(forbidden("def macroLike : Nat := 1").is_empty());
        assert!(forbidden("def unsafeLike : Nat := 1").is_empty());
    }
}
