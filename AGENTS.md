# Aurora HAK Explorer repository guide

## Purpose and scope

Aurora HAK Explorer (AHE) is a native Rust/egui desktop application for Linux
and Windows. It creates, edits, inspects, merges, and extracts Aurora ERF-family
archives used by Neverwinter Nights, and browses BioWare BIFF archives
read-only. It also previews Aurora resources and delegates complete MDL
compile/decompile exports to the bundled Rust `nwnmdlcomp` helper.

The application is intentionally feature-complete. Preserve its established
desktop workflow and visual identity. Maintenance work should prioritize data
correctness, crash/corruption prevention, security, Aurora/NWN compatibility,
regression prevention, and then measured performance or concrete UX defects.
Do not turn maintenance into speculative feature development or a redesign.

## Start here

Before changing code:

1. Inspect the existing implementation and trace the affected workflow.
2. Search the repository for existing functionality before implementing
   anything new.
3. Never duplicate an existing subsystem merely because its implementation was
   not immediately obvious.
4. Prefer a focused fix or extension over a rewrite.
5. Preserve established user-facing behavior unless the request explicitly
   changes it or a verified defect requires correction.
6. Add a regression test for a bug whenever practical.
7. Do not claim a command, platform, format, or behavior was tested unless that
   exact validation actually ran successfully.
8. Avoid speculative features during audits, maintenance, and bug fixes.

## Repository map and architecture

- `src/main.rs` is the application entry point and owns the egui UI, commands,
  tab state, import conflicts, undo/redo, previews, background texture lookup,
  and background MDL conversion jobs. It is large because state transitions
  remain centralized in `HakEditor`; do not introduce a competing state store.
- `src/archive.rs` is the archive model and ERF/HAK/MOD/SAV/BIFF parser,
  serializer, importer, merge layer, and atomic extraction implementation.
  `Archive::view_key()` combines an archive identity and resource revision for
  UI cache invalidation.
- `src/resource_types.rs` is the single canonical mapping between Aurora
  resource type IDs and extensions, including supported NWN:EE additions and
  stable `type_xxxx` names for unknown IDs. Do not duplicate this table.
- `src/mdl.rs` is a conservative, bounds-checked parser used for static preview
  geometry and metadata. It is not the authoritative full model converter.
- `src/game_resources.rs` indexes selected NWN installation KEY files and loads
  required MDL/MTR data from BIFF files. BIF resolution must stay within the
  selected installation root.
- `src/drag_out.rs` and `src/dnd_extract.rs` implement Linux X11/XWayland and
  KDE/D-Bus drag-out behavior. `src/drag_out_windows.rs` is the Windows native
  drag implementation.
- `src/drag_cleanup.rs` and `src/save_cleanup.rs` own bounded, same-user cleanup
  records for temporary drag and interrupted-save artifacts.
- `src/single_instance.rs` forwards file-open requests to the existing process
  through a bounded local IPC protocol.
- `tools/aurora-nwnmdlcomp/` is a separate GPL Rust package with a pinned
  nightly toolchain and vendored `nwnrs-types`. Its CLI is the complete model
  compiler/decompiler used by AHE export jobs.
- `tools/linux/nwnmdlcomp` and `tools/windows/nwnmdlcomp.exe` are checked-in,
  generated release helpers. Linux packages install the former beside AHE;
  the Windows helper is embedded into the application binary.
- `vendor/` contains deliberate local dependency patches. Read each
  `AHE-PATCH.md` and preserve those changes when updating the related crate.
- `packaging/` contains AppImage, portable Linux, Windows ZIP, desktop,
  AppStream, MIME, icon-resource, and Linux portability tooling.
- `.github/workflows/ci.yml` runs formatting, strict Clippy, tests, release
  builds, packaging shell checks, and dependency audits for the app and model
  compiler source.

The normal archive workflow is:

`native file input -> Archive::open validation -> key/resource table parsing ->
Entry representation -> HakEditor tab/state -> filtered/sorted resource view ->
preview or background model conversion -> atomic export -> temporary-artifact
cleanup or archive reload after save`.

An archive is added to the tab set only after parsing succeeds. Failed opens do
not replace the current archive. Saves write and sync a journaled temporary
file, apply permissions before replacement, atomically persist it, and reopen
the result so UI state reflects bytes actually written.

## Aurora and Neverwinter Nights invariants

- HAK, ERF, MOD, and SAV use the ERF layout. V1.0 has 16-byte ResRefs and is the
  NWN/NWN:EE form; V1.1 has 32-byte names and is used by NWN2 content.
- Real NWN `.sav` files use the `MOD ` signature. `ArchiveKind::Sav` is selected
  from a `MOD ` file with a `.sav` extension; do not change it to `SAV `.
- ERF offsets and sizes are 32-bit little-endian. Written archives, individual
  payloads, tables, and the final file end must remain representable within
  that format.
- NWN/NWN:EE consumes ERF key and resource-list rows positionally. Although the
  key row contains a nominal resource ID, the engine's mounted-archive path and
  the project's bundled ERF reader ignore it. Writers must still emit the
  conventional sequential value, but readers must not reject otherwise safe
  archives solely for duplicate or out-of-range values in that unused field.
- Unknown 16-bit resource type IDs must remain loadable and extractable using
  their stable `type_xxxx` extension. Import remains limited to known NWN/EE
  resource types.
- BIFF V1 files have no ResRefs when opened without a KEY, so direct browsing
  uses stable `resN.extension` names. BIFF is read-only. Fixed-resource BIFF
  tables are explicitly unsupported and must produce an error rather than
  being silently omitted.
- Aurora lookup is case-insensitive. Entry identity is the ASCII-lowercased
  ResRef plus type ID; two types may legitimately share a ResRef.
- Real community archives can contain duplicate `(ResRef, type ID)` keys. NWN
  resolves the first key-table occurrence and leaves later occurrences
  shadowed. `Archive::entries` deliberately preserves every physical entry for
  inspection and round trips; stable sorting, effective lookup, extraction,
  import, and merge behavior must retain first-entry-wins precedence. Never
  turn logical duplicates alone into a fatal parse error.
- Imported ResRefs follow the engine-safe lowercase ASCII letter/digit/
  underscore rule. Existing community archives intentionally tolerate a
  narrow set of safe noncanonical ASCII names (for example spaces, hyphens,
  and plus signs). Do not “modernize” these rules or silently rewrite existing
  archive keys.
- Preserve the existing legacy localized-string compatibility exception for
  archives made by the old `erf` utility. It is deliberately narrow.
- MDL preview parsing is conservative. Complete compile/decompile exports must
  go through the bundled `nwnmdlcomp`, not the preview serializer.

Preserve Aurora/NWN format fidelity even where it differs from modern
filesystem conventions. Do not invent format rules; use project evidence,
authoritative BioWare specifications, and verified real-world compatibility.

## Untrusted-input and output-safety rules

Treat every archive and binary resource as untrusted input.

- Never trust signatures alone, or any offset, count, size, length, resource
  ID, type ID, array header, controller index, table entry, or arithmetic
  result read from a file.
- Use checked arithmetic before range creation or allocation. Apply practical
  count/size budgets before `reserve`, `resize`, collection, decoding, or
  traversal. Prefer `try_reserve` for input-sized collections.
- Validate a range against the containing region, not merely the entire file.
  Metadata tables and nonempty payloads must not overlap headers or metadata.
- Use `read_exact` when a declared resource/table length is required. A short
  copy is corruption, not a successful smaller resource.
- Avoid recursion or quadratic scans on attacker-controlled hierarchies and
  counts. Keep traversal queues and aggregate budgets bounded.
- Reject malformed input with contextual `io::Error`/`Result` values. Do not
  panic, hang, allocate absurd memory, return dangerously partial structures,
  or leave stale application state visible.
- Extraction names must remain a single safe path component. Reject traversal,
  absolute paths, separators, controls, Windows devices, generated filename
  collisions, and platform aliases as applicable.
- Resource and converted-model outputs use same-directory temporary files and
  atomic replacement. Do not replace these writes with `File::create`,
  `fs::write`, or `fs::copy` to a user-selected final path: those follow
  symlinks and expose partial output.
- Never export a resource over its source file or a converted model over the
  open archive. Preserve the destination-symlink regression coverage.
- KEY/BIF resolution must be revalidated within the chosen installation root,
  including after canonicalization; never restore ancestor walking.
- Validate supermodel/material resource stems before joining them to a model
  workspace path. Keep the iterative supermodel walk and its aggregate
  dependency count/byte budgets. Compiler stdout/stderr must remain bounded
  while pipes are fully drained.

## UI and state conventions

- `HakEditor` holds the active state and a `Vec<TabState>`. Call
  `sync_current_tab()` before switching or closing tabs, and load all relevant
  state through `load_tab()`.
- Selection uses entry indices for the visible tab. Logical lookup and
  selection restoration use case-insensitive `(ResRef, type ID)` keys, while
  edit history targets each physical `Entry` through its transient instance ID
  so duplicate resources cannot corrupt undo/redo. Preserve an existing
  instance ID when replacing that entry; assign a fresh one only for a new
  physical entry.
- Batch imports deliberately defer sorting and `Archive::view_key()` revision
  changes until `finish_bulk_add()`. Finish a changed batch exactly once.
- Clear or revision-key image/model/render caches after resource changes and
  tab loads. Cache keys must include the archive identity and revision, not
  only a tab index, filename, or size.
- Opening and conversion failures must keep the previous usable state. Saving
  clears dirty state only after the atomic save and reload succeed.
- Keep potentially long compilation/decompilation and installation indexing
  work off the UI thread. Existing import work is frame-budgeted. Do not add
  expensive filesystem scans, decoding, sorting, or parsing to egui paint
  loops without a measured reason.
- Use `HakEditor::fail` for concise user context while preserving useful lower
  level error details. Avoid raw implementation noise in dialog titles.
- Unsafe Rust is forbidden in the model compiler and should remain confined to
  narrow, reviewed OS integration points in the app.

## Build and development commands

The root package uses stable Rust (edition 2024):

```sh
cargo run -- [archive.hak]
cargo check --all-targets
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets
cargo build --locked
cargo build --locked --release
cargo audit --deny warnings
```

Run compiler checks separately; its `rust-toolchain.toml` pins
`nightly-2026-07-17`:

```sh
cd tools/aurora-nwnmdlcomp
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release
cargo audit --deny warnings
```

Prefer small deterministic fixtures assembled in tests. Do not commit large
archive/model corpora. Parser fixes should cover the precise malformed layout,
safe failure behavior, and any state/output invariant that regressed. Keep
valid V1.0, V1.1, empty, zero-length, duplicate/unknown-type, and legacy
compatibility cases represented.

## Release and packaging

The application version is owned by root `Cargo.toml`; the lockfile package
entry, `CHANGELOG.md`, and AppStream release entry must agree. About/version
display and package filenames derive from Cargo metadata. The model compiler
has an independent version in its own `Cargo.toml`, lockfile, and changelog.

Release validation commands:

```sh
# Native release build
cargo build --locked --release

# Portable glibc 2.17 Linux binary, AppImage, and ZIP
packaging/build-portable-linux-binary.sh
packaging/build-appimage.sh
packaging/build-linux-portable.sh

# Windows x86-64 static-CRT executable and ZIP from Linux
packaging/build-windows-portable.sh

# Verify shell syntax and a produced Linux binary/helper
bash -n packaging/*.sh
packaging/check-linux-portability.sh PATH_TO_BINARY
```

Portable Linux builds require `cargo-zigbuild`; AppImage creation requires
`appimagetool` (set `APPIMAGETOOL` when it is not at the script default).
Windows packaging requires `cargo-xwin` and `llvm-rc`. The Windows ZIP must
contain its version-substituted `README-WINDOWS.txt`, `CHANGELOG.md`, `LICENSE`,
and `THIRD_PARTY_NOTICES.md`.

When model compiler source changes, rebuild and validate both checked-in helper
binaries rather than leaving source and shipped behavior out of sync:

```sh
cd tools/aurora-nwnmdlcomp
cargo zigbuild --locked --release --target x86_64-unknown-linux-gnu.2.17
cargo xwin build --locked --release --target x86_64-pc-windows-msvc
```

Copy the resulting binaries to `tools/linux/nwnmdlcomp` and
`tools/windows/nwnmdlcomp.exe`, then rerun compiler tests, AHE tests that invoke
the helper, and `packaging/check-linux-portability.sh tools/linux/nwnmdlcomp`.
Do not claim the large corpus qualification in `QUALIFICATION.md` was rerun
unless that external corpus was actually available and processed.

Platform details to preserve:

- Linux AppImage startup prefers X11/XWayland when `DISPLAY` exists because KDE
  file-drop negotiation is more reliable there. KDE drag extraction also uses
  a scoped session D-Bus bridge and bounded cleanup records.
- Windows uses a statically linked CRT, native drag-out support, an embedded
  application resource, and the embedded Windows model helper extracted to a
  private temporary directory for the session.
- Test both platform-specific code paths in CI or an appropriate target build;
  a Linux-only run does not verify Windows behavior.

`target/`, `target-portable*/`, `build/`, and generated AppImages/ZIPs are not
source and should not be committed. Cargo lockfiles are generated through
Cargo, not hand-maintained. Checked-in helper executables are release artifacts:
never edit them manually, and change them only as the reproducible result of a
reviewed compiler-source update. Keep unrelated user worktree changes intact.

After any change, run the narrow relevant tests first, then formatting, strict
Clippy, the complete test suites, dependency audit when dependencies changed,
and an appropriate release build. Review warnings and the final diff; do not
hide problems with broad lint suppressions or leave debugging/temporary files.
