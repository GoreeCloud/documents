# GoreeCloud Documents

Your documents. Organized. Protected. Preserved.

I will build an original privacy-first, open-source, self-hosted document management and preservation platform. Planned capabilities include universal ingestion, offline scanning, OCR, metadata and collections, permission-aware search, workflows, archival validation, portable recovery, native clients and optional local intelligence. This development branch adds a local-only Alpha.1 foundation candidate; no production deployment or release.

See [Roadmap](docs/ROADMAP.md), [Features](docs/FEATURES.md), and [Objectives](docs/OBJECTIVES.md). The authoritative private project dossier is maintained separately in OpenCloud. Original first-party work is licensed under AGPL-3.0-or-later; third-party terms remain applicable.

## Local synthetic acceptance (Linux)

Requires Rust 1.99.1 and Node 24. Use a disposable private directory only.

```sh
cargo +1.99.1 test --locked
cargo +1.99.1 build --locked
(cd apps/web && npm ci && npm run build)
python3 tests/smoke.py
```

For manual testing set DOCUMENTS_DATA to an owner-only directory, DOCUMENTS_WEB to the built apps/web/dist path, DOCUMENTS_TOKEN to a randomly generated 32-byte hex token (never commit it), and run target/debug/goreecloud-documents. The service binds 127.0.0.1 only. Use target/debug/documents list/import/verify locally against the same data root. Synthetic inputs only; 16 MiB maximum. See SECURITY.md. The web interface has not been visually qualified.
