use fluxio_app::model::message_form::FormTemplate;
use fluxio_app::settings::Draft;
use fluxio_core::{MessageTemplate, TemplateScope, UsedTemplate};

const TEXT: &str = "type: subject\n\n# Why this change?\n\n# Ticket\nRefs: \n";

fn template(text: &str) -> FormTemplate {
    FormTemplate::new(&MessageTemplate {
        used: Some(UsedTemplate {
            file: ".gitmessage".into(),
            scope: TemplateScope::Here,
            text: Some(text.into()),
        }),
        ..Default::default()
    })
}

fn draft(title: &str, body: &str) -> Draft {
    Draft {
        title: title.into(),
        body: body.into(),
    }
}

#[test]
fn the_first_line_is_the_title() {
    let form = template(TEXT);
    let body = "# Why this change?\n\n# Ticket\nRefs: ";
    assert_eq!(form.draft, draft("type: subject", body));
    assert!(form.has_title(" type: subject "));
    assert!(!form.has_title("fix: subject"));
}

#[test]
fn a_first_line_that_guides_is_not_the_title() {
    let form = template("# Title in 50 letters\n\nRefs:\n");
    assert_eq!(form.draft, draft("", "# Title in 50 letters\n\nRefs:"));
    assert!(!form.has_title(""));
}

#[test]
fn only_the_guides_of_the_template_are_taken_away() {
    let typed = draft(
        "fix: dates",
        "# Why this change?\nThey were wrong.\n\n# Ticket\n#12 is fixed\nRefs: 12",
    );
    assert_eq!(
        template(TEXT).clean(&typed),
        "fix: dates\n\nThey were wrong.\n\n#12 is fixed\nRefs: 12"
    );
    // Nothing typed: no empty line is left at the top.
    let left = template(TEXT).draft;
    assert_eq!(template(TEXT).clean(&left), "type: subject\n\nRefs:");
}

#[test]
fn without_a_template_the_message_is_what_is_typed() {
    let typed = draft("One", "# two\n\n\nthree");
    let none = FormTemplate::new(&MessageTemplate::default());
    assert_eq!(none, FormTemplate::default());
    assert_eq!(none.clean(&typed), typed.message());
}
