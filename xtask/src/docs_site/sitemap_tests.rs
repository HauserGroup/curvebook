use super::*;

#[test]
fn repo_links_az_dedup_and_section_metadata() {
    assert_eq!(
        (
            normalize_repo_rel(Path::new("docs/reference"), "../../README.md").as_deref(),
            normalize_repo_rel(Path::new("docs/reference"), "../../../../../../README.md")
        ),
        (Some("README.md"), None)
    );
    let (meta, known) = (
        SiteMeta { version_label: "v0.1.0".into(), commit_sha: None, release_date: None, is_release_snapshot: false, is_tagged_release: false },
        BTreeMap::new(),
    );
    let res = RepoLinkResolver {
        source_repo_rel: "docs/reference/get-started.md",
        current_site_rel: "get-started.html",
        repo_root: Path::new("."),
        meta: &meta,
        known_site_targets: &known,
        broken_links: std::cell::RefCell::new(Vec::new()),
    };
    assert_eq!(
        (res.resolve_href("HTTPS://example.com/a"), res.resolve_image("HTTP://example.com/a.png")),
        ("HTTPS://example.com/a".into(), "HTTP://example.com/a.png".into())
    );
    let _ = res.resolve_href("../../../../../../../../README.md");
    assert!(!res.broken_links.borrow().is_empty());
    let sorted = sort_and_dedup_az(&[
        AzEntry { term: "Alpha".into(), category: "Cat".into(), rel_href: "a.html".into() },
        AzEntry { term: "alpha".into(), category: "Cat".into(), rel_href: "b.html".into() },
        AzEntry { term: "Alpha".into(), category: "Cat".into(), rel_href: "a.html".into() },
    ]);
    let PageSource::PreRendered { body_html, toc, .. } = build_az_index_page(&sorted).source else { panic!("expected PreRendered") };
    assert!(body_html.contains("<strong>2</strong> documented entries") && body_html.matches("href=\"a.html\"").count() == 1 && toc.is_empty());
    assert_eq!((format_page_count(1), format_page_count(2)), (String::from("1 page"), String::from("2 pages")));
}
