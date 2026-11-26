# Plan: EPUB layout and web navigation

1. Reconcile interrupted changes and preserve the pre-existing documentation edits. Independently review URL resolution, safe GET and pager state.
2. Finish web navigation: focused public rendering and real PTY keyboard, mouse, back, error and credential-isolation tests; fix review findings. Verify bounded resource use, redirect policy, graphics and terminal cleanup.
3. Implement and test EPUB prose indentation and explicit supported style handling without changing other formats or breaking link/anchor coordinates.
4. Reproduce Odom EPUB image issues in Ghostty and implement bounded image/layout fixes with generated fixtures; verify image legibility and text layout visually and behaviorally.
5. Complete shell-startup filename detection and test local files, URLs, explicit overrides and ambiguous stdin. Do not guess arbitrary languages.
6. Update long-lived feature specification, changelog and wiki; independently review the finished diff and remediate findings.
7. Run the full repository gate and documentation checks. Only after all accepted work passes, make logical commits, create the dedicated 0.9.3 release commit and annotated tag, push normally, and verify the remote refs. Do not deploy the local web overlay.
