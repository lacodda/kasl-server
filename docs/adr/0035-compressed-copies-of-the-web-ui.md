# 0035. Compressed copies of the web UI

Date: 2026-12-11

Status: Accepted

## Context

The web UI is embedded in the binary and was served as it was built: over six
hundred kilobytes of script and styles on a first visit, uncompressed. Behind a
reverse proxy the proxy may compress it. The installation this server is made
for often has none - a small machine on an office network, opened from a phone.

## Decision

**Compress once, when the UI is built.** A Vite plugin
(`frontend/tools/precompress.ts`) stores each text file of `dist` twice more,
as brotli at its highest quality and as gzip at level 9. `rust-embed` takes the
copies like any other file, and the server answers with the one the browser's
`Accept-Encoding` takes, brotli first.

The alternative was a compression layer in the router. It would spend the
server's processor on the same bytes again for every visitor, at a setting low
enough to be quick, and bring a compressor into the binary. The files never
change after the build, so the work has one right time.

**Both encodings.** Browsers offer brotli only over HTTPS, and a server on a
home network is often plain HTTP. Gzip alone would do for everybody but is
larger; brotli alone would do nothing for the installation this was asked for.

**The API is not compressed.** Its answers are small next to the bundle, and
compressing a response that mixes a secret with input from the request is how
BREACH works.

## Consequences

- The binary and the published crate grow by the size of the copies, a few
  hundred kilobytes.
- Every file of the UI is answered with `Vary: Accept-Encoding`.
- A copy is not served under its own name: `/assets/index.js.gz` is a path the
  app does not know, like any other.
- A binary built without the plugin's copies serves the plain files.
