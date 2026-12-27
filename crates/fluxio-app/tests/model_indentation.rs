use fluxio_app::model::indentation::{Indentation, indentation_of};

fn of(text: &str) -> (usize, bool) {
    let Indentation { width, with_tabs } = indentation_of(text);
    (width, with_tabs)
}

#[test]
fn a_text_goes_on_as_it_is_indented() {
    assert_eq!(of("fn a() {\n    b();\n}\n"), (4, false));
    assert_eq!(of("a:\n  b:\n    c: 1\n"), (2, false));
    assert_eq!(of("all:\n\techo\n\techo\n"), (4, true));
    assert_eq!(of("nothing\n\nhere\n"), (4, false));
}
