use mu::{Options, present_interactive_web};

#[test]
fn web_regions_exclude_prose_and_mixed_graphemes() {
    let html = "<p>abcdefghijklmnop <a href='https://example.test/a'>αβγδεζηθ</a> tail</p><p><a href='https://example.test/a'>A</a>́Z <a href='https://example.test/b'>B</a></p>";
    let mut options = Options::new(20, true);
    options.links = true;
    let rendered = present_interactive_web(html, &options, "https://example.test/");
    let spans = |index: usize| {
        rendered.link_regions[index]
            .spans
            .iter()
            .map(|s| (s.line, s.start, s.end))
            .collect::<Vec<_>>()
    };
    assert_eq!(spans(0), [(1, 0, 8)]);
    assert!(spans(1).is_empty());
    assert_eq!(spans(2), [(3, 3, 4)]);
}
