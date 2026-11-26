use mu::{Format, Options, present_interactive, present_interactive_web};

#[test]
fn web_links_resolve_and_preserve_rendering_and_regions() {
    let html =
        "<p><a href='../next?q=1#part'>Alpha</a> and <a href='https://other.test/x'>Beta</a></p>";
    let options = Options::default();
    let output = present_interactive_web(html, &options, "https://example.test/a/b/page?old=1");
    assert_eq!(
        output.document.text,
        present_interactive(html, Format::Html, &options)
            .document
            .text
    );
    assert_eq!(
        output
            .document
            .links
            .iter()
            .map(|l| l.target.as_str())
            .collect::<Vec<_>>(),
        [
            "https://example.test/a/next?q=1#part",
            "https://other.test/x"
        ]
    );
    assert_eq!(output.link_regions.len(), 2);
    for (index, region) in output.link_regions.iter().enumerate() {
        assert_eq!(region.link, index);
        assert!(!region.spans.is_empty());
        let link = &output.document.links[index];
        let span = &region.spans[0];
        assert_eq!((span.line, span.start), (link.line, link.column));
        assert_eq!(span.end - span.start, link.label.len());
    }
}

#[test]
fn web_links_reject_unsafe_targets_and_bad_base() {
    let html = "<p><a href='javascript:alert(1)'>bad</a> <a href='mailto:x@y'>mail</a> <a href='https://user:pw@host/x'>credentials</a> <a href='//good.test/path'>good</a> <a href='a%zz'>bad escape</a></p>";
    let options = Options::default();
    let output = present_interactive_web(html, &options, "https://example.test/page");
    assert_eq!(output.document.links.len(), 1);
    assert_eq!(output.document.links[0].target, "https://good.test/path");
    assert!(
        present_interactive_web(html, &options, "https://user:pw@example.test/")
            .document
            .links
            .is_empty()
    );
}

#[test]
fn query_fragment_and_root_paths_resolve() {
    let html = "<a href='?new=1'>query</a> <a href='#top'>fragment</a> <a href='/root'>root</a>";
    let output = present_interactive_web(
        html,
        &Options::default(),
        "https://example.test/a/page?old=1",
    );
    assert_eq!(
        output
            .document
            .links
            .iter()
            .map(|l| l.target.as_str())
            .collect::<Vec<_>>(),
        [
            "https://example.test/a/page?new=1",
            "https://example.test/a/page?old=1#top",
            "https://example.test/root"
        ]
    );
}

#[test]
fn web_rejects_credentials_in_osc8() {
    let options = Options {
        links: true,
        ..Options::default()
    };
    let output = present_interactive_web(
        "<a href='https://user:secret@example.test/x'>label</a>",
        &options,
        "https://example.test/",
    );
    assert!(output.document.links.is_empty());
    assert!(!output.document.text.contains("\x1b]8;;"));
}

#[test]
fn web_honors_first_base_href() {
    let html = "<head><base href='../assets/'><base href='https://wrong.test/'></head><body><a href='x'>x</a></body>";
    let output = present_interactive_web(html, &Options::default(), "https://example.test/a/page");
    assert_eq!(
        output.document.links[0].target,
        "https://example.test/assets/x"
    );
}

#[test]
fn web_resolves_encoded_dot_segments() {
    let html = "<a href='%2e%2e/x'>x</a><a href='.%2E/y'>y</a>";
    let output =
        present_interactive_web(html, &Options::default(), "https://example.test/a/b/page");
    assert_eq!(
        output
            .document
            .links
            .iter()
            .map(|l| l.target.as_str())
            .collect::<Vec<_>>(),
        ["https://example.test/a/x", "https://example.test/a/y"]
    );
}

#[test]
fn web_ignores_question_mark_in_base_fragment() {
    let output = present_interactive_web(
        "<a href='#new'>x</a>",
        &Options::default(),
        "https://example.test/page#old?fake",
    );
    assert_eq!(
        output.document.links[0].target,
        "https://example.test/page#new"
    );
}

#[test]
fn absolute_web_urls_normalize_encoded_dot_segments() {
    let html = "<a href='https://other.test/a/%2e%2e/b?x=1#mark'>one</a> <a href='//other.test/a/.%2E/c'>two</a>";
    let output = present_interactive_web(html, &Options::default(), "https://example.test/page");
    assert_eq!(
        output
            .document
            .links
            .iter()
            .map(|link| link.target.as_str())
            .collect::<Vec<_>>(),
        ["https://other.test/b?x=1#mark", "https://other.test/c"]
    );
}

#[test]
fn web_anchors_coexist_with_link_regions() {
    let html = "<p><a href='#target'>Jump</a></p><p id='target'>Destination <a href='/next#mark'>Next</a></p>";
    let output = present_interactive_web(html, &Options::default(), "https://example.test/page");
    let anchor = output
        .document
        .anchors
        .iter()
        .find(|a| a.id == "target")
        .expect("anchor metadata");
    assert!(
        output
            .document
            .text
            .lines()
            .nth(anchor.line)
            .unwrap()
            .contains("Destination")
    );
    assert_eq!(
        output
            .document
            .text
            .lines()
            .nth(anchor.line)
            .unwrap()
            .find("Destination"),
        Some(anchor.column)
    );
    assert_eq!(output.document.links.len(), 2);
    assert_eq!(output.link_regions.len(), 2);
}
