use super::*;
use mu::NavigationSpan;

fn web_pager() -> Pager {
    let document = Rendered {
        text: "first\nsecond link here\nthird\nfourth".into(),
        links: vec![NavigationLink {
            target: "https://example.org/next".into(),
            label: "link".into(),
            line: 1,
            column: 7,
        }],
        ..Rendered::default()
    };
    let mut pager = Pager::new_with_navigation("web", document, 2, true);
    pager.regions = vec![LinkRegion {
        link: 0,
        spans: vec![NavigationSpan {
            line: 1,
            start: 7,
            end: 11,
        }],
    }];
    pager
}

#[test]
fn keyboard_follow_returns_target_and_departure_view() {
    let mut pager = web_pager();
    pager.view.top = 1;
    pager.handle(Key::Nav(Action::NextLink));
    pager.handle(Key::Enter);
    assert_eq!(
        pager.navigation.take(),
        Some(NavigationRequest {
            url: "https://example.org/next".into(),
            view: PageView { top: 1, left: 0 }
        })
    );
}

#[test]
fn mouse_follows_only_painted_region_and_restores_departure_view() {
    let mut pager = web_pager();
    pager.columns = 6;
    pager.restore_view(PageView { top: 1, left: 5 });
    pager.handle(Key::Mouse(MouseEvent::LeftPress { row: 0, column: 1 }));
    assert_eq!(pager.navigation, None);
    pager.handle(Key::Mouse(MouseEvent::LeftPress { row: 0, column: 2 }));
    let request = pager.navigation.take().unwrap();
    assert_eq!(request.view, PageView { top: 1, left: 5 });
    let mut revisited = web_pager();
    revisited.columns = 6;
    revisited.restore_view(request.view);
    assert_eq!((revisited.view.top, revisited.left), (1, 5));
    revisited.restore_view(PageView {
        top: usize::MAX,
        left: usize::MAX,
    });
    assert_eq!((revisited.view.top, revisited.left), (2, 10));
}

#[test]
fn legacy_mode_excludes_web_links_and_epub_anchors_still_work() {
    let mut web = web_pager();
    web.web_navigation = false;
    let links = web.links.clone();
    web.set_navigation(vec![], links);
    web.handle(Key::Nav(Action::NextLink));
    web.handle(Key::Enter);
    assert!(web.navigation.is_none());
    assert!(web.selected_link.is_none());

    let mut book = Pager::new_with_navigation(
        "book",
        Rendered {
            text: "link\nline\nanchor\nend".into(),
            anchors: vec![Anchor {
                id: "chapter".into(),
                line: 2,
                column: 0,
            }],
            links: vec![NavigationLink {
                target: "chapter".into(),
                label: "link".into(),
                line: 0,
                column: 0,
            }],
            ..Rendered::default()
        },
        1,
        true,
    );
    book.handle(Key::Nav(Action::NextLink));
    book.handle(Key::Enter);
    assert_eq!(book.view.top, 2);
    assert!(book.navigation.is_none());
    book.handle(Key::Nav(Action::Back));
    assert_eq!(book.view.top, 0);
}

#[test]
fn unsupported_targets_do_not_enter_link_cycle() {
    let mut pager = web_pager();
    let mut links = pager.links.clone();
    links[0].target = "javascript:alert(1)".into();
    pager.set_navigation(vec![], links);
    pager.handle(Key::Nav(Action::NextLink));
    pager.handle(Key::Enter);
    assert!(pager.navigation.is_none());
    assert!(pager.selected_link.is_none());
}

#[test]
fn mixed_case_http_schemes_are_selectable() {
    assert!(is_web_target("HTTPS://example.test/path"));
}
