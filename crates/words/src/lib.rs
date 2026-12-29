//! The words on screen, in every language of the application.
//!
//! Code has the text in Spanish: `t!("Guardar")`, `t!("{n} de {total}")`. The other languages
//! are in one file each, with a line for each text: `Guardar = Save`. A text that is missing in
//! one of them does not compile, and neither does one with other values inside.

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

/// Variant of `Language`, and its file. To add one, add it here and in the domain.
const CATALOGS: [(&str, &str); 1] = [("En", include_str!("../en.txt"))];

/// Gives a `&'static str`, or a `String` when the text has values inside, written like in `format!`.
///
/// The same words can need another translation somewhere else: `t!("mar|month")` shows `mar`.
#[proc_macro]
pub fn t(input: TokenStream) -> TokenStream {
    let mut input = input.into_iter();
    let Some(TokenTree::Literal(literal)) = input.next() else {
        return error("the first thing is the text in Spanish", Span::call_site());
    };
    let span = literal.span();
    let written = literal.to_string();
    let Some(text) = written.strip_prefix('"').and_then(|text| text.strip_suffix('"')) else {
        return error("the first thing is the text in Spanish", span);
    };
    let values: TokenStream = input.collect();

    let mut arms = arm("Es", say(text.split('|').next().unwrap_or_default(), &values, span));
    for (language, catalog) in CATALOGS {
        let Some(translated) = find(catalog, text.trim()) else {
            return error(&format!("`{}` is not in the catalog of `{language}`", text.trim()), span);
        };
        // Spaces next to a value belong to the sentence around it.
        let start = &text[..text.len() - text.trim_start().len()];
        let end = &text[text.trim_end().len()..];
        arms.extend(arm(language, say(&format!("{start}{translated}{end}"), &values, span)));
    }
    let mut matched: TokenStream = code("match crate::words::language()");
    matched.extend([TokenTree::Group(Group::new(Delimiter::Brace, arms))]);
    // In parentheses, so it is an expression wherever it is.
    TokenTree::Group(Group::new(Delimiter::Parenthesis, matched)).into()
}

fn find<'a>(catalog: &'a str, text: &str) -> Option<&'a str> {
    catalog.lines().find_map(|line| line.strip_prefix(text)?.strip_prefix(" = "))
}

fn arm(language: &str, said: TokenStream) -> TokenStream {
    let mut arm = code(&format!("::aedes_domain::region::Language::{language} =>"));
    arm.extend(said);
    arm.extend(code(","));
    arm
}

fn say(text: &str, values: &TokenStream, span: Span) -> TokenStream {
    let Ok(mut literal) = format!("\"{text}\"").parse::<Literal>() else {
        return error("the translation is not a valid text", span);
    };
    // Values written inside the text belong to the code that says it.
    literal.set_span(span);
    let literal = TokenTree::Literal(literal);
    if !text.contains('{') && values.is_empty() {
        return literal.into();
    }
    let mut inside: TokenStream = literal.into();
    inside.extend(values.clone());
    let mut said = code("::std::format!");
    said.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, inside))]);
    said
}

fn code(text: &str) -> TokenStream {
    text.parse().unwrap_or_default()
}

fn error(message: &str, span: Span) -> TokenStream {
    let mut message = Literal::string(message);
    message.set_span(span);
    let inside = Group::new(Delimiter::Parenthesis, TokenTree::Literal(message).into());
    let mut mark = Punct::new('!', Spacing::Alone);
    mark.set_span(span);
    [TokenTree::Ident(Ident::new("compile_error", span)), TokenTree::Punct(mark), TokenTree::Group(inside)]
        .into_iter()
        .collect()
}
