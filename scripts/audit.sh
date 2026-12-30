#!/bin/sh
# Fails on a high or critical advisory against an installed npm package. Run
# from app/ by `just check` and ci's lint job, never by a commit hook: the
# answer depends on today's advisory database, not on what is being committed.
#
# An exception, should one be needed, says why it is safe and when it goes.
#
# Not ignores but fixed for this audit, by app/package.json's `overrides`:
# - parse5 at 8.1.1 under babel-plugin-jsx-dom-expressions 0.40.10, Solid's
#   JSX compiler, whose `^7.1.2` stops at 7.3.0 (GHSA-wp8c-jm64-5g84). 8.x
#   ships only as an ES module, which the compiler's `require` loads on Node
#   26. Goes once the compiler asks for 8.1.1 or later; 0.40.14 does not.
#
# Ignored: GHSA-fc5q-39xc-vjpf, a ReDoS in picomatch through 4.0.7 with no
# fixed release to move to. picomatch is only in vite's and vitest's tree,
# never in the app, where it compiles the globs our own config names; the
# attack needs the glob itself to be the attacker's. Goes once picomatch
# publishes a fix.
#
# Ignored: GHSA-hrxw-jjj6-2g2j, a bypass of the SAFE_FOR_TEMPLATES option in
# DOMPurify before 3.5.0. monaco-editor 0.56.0 bundles its own copy of 3.4.8 and
# never imports the npm package, so an override would quiet this audit and leave
# the app as it is. Monaco never sets that option: grep its esm/ again on every
# Monaco bump. Goes once monaco-editor pins 3.5.0 or later; 0.57.0 still pins
# 3.4.15.
exec bun audit --audit-level=high \
	--ignore=GHSA-fc5q-39xc-vjpf \
	--ignore=GHSA-hrxw-jjj6-2g2j
