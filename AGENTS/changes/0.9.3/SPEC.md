# Change: EPUB layout and web navigation

Status: in progress; not release-ready. Baseline: v0.9.2, cb18ffa. The worktree also contains documentation changes carried over from the previous round.

## Agreed scope

- EPUB: indent ordinary prose, respecting explicit no-indent and hanging-indent styles where feasible. Keep headings, lists, tables, captions, code and image-only blocks appropriate to their structure. Improve image fitting, quality and surrounding layout; keep images on their own lines. Exercise the user's Odom CCNA EPUB read-only and use synthetic fixtures for automated tests.
- Webpages: select and follow links in mu with keyboard and mouse; Back returns to the previous page and reading position. Navigate with a fresh safe HTTP(S) GET without inheriting credentials, custom headers or method. Preserve existing EPUB navigation and constrain redirects and unsafe destinations.
- Detect conventional extensionless shell startup filenames and apply existing shell highlighting. General language guessing for ambiguous pipes is deferred; preserve existing shebang detection and explicit format overrides.
- Preserve the user's book and existing work. The user authorized committing, tagging and pushing the verified 0.9.3 release, not creating a hosted release or deploying the web site.

## Acceptance

Use synthetic extraction/rendering fixtures, real CLI and pager PTY tests, independent review, and visual Ghostty verification of image behavior. Update the Unreleased changelog, affected wiki pages and feature specification. Pass the CONTRIBUTING release gate, documentation and whitespace checks before any release commit or tag. Follow the repository's dedicated release-commit procedure. The local web content directory is an untracked gitlink checkout without Git metadata: do not claim its overlay is committed or deployed.
