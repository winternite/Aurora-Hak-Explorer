# Aurora Hak Explorer

Aurora Hak Explorer (AHE) is a native, dark-themed, open-source archive and model utility for Neverwinter Nights on Linux and Windows. It is intended as a modern replacement for the classic `nwhak.exe` workflow.

See [CHANGELOG.md](CHANGELOG.md) for release history.

## Features

- Open and validate ERF V1.0/V1.1 containers and read-only BIFF V1 archives
- Create HAK, ERF, MOD, and SAV archives
- Add individual resources or every supported file in a directory
- Extract selected resources or an entire archive
- Delete resources and merge archives
- Preserve unknown resource type IDs
- Stream large resources instead of loading an entire archive into memory
- Rewrite archives through a temporary file to avoid corrupting the original
- Prompt to save or discard unsaved archives before closing tabs or quitting
- Native dark interface with multiple archive tabs
- Switch between remembered System, Dark, and Light appearance modes (Dark by default)
- Preview TGA, DDS, PLT, PNG, JPEG, BMP, GIF, TIFF, WebP, and other supported images in the Details pane
- Preview MTR material files as text and inspect BMU/MP3 audio properties in the Details pane
- Browse complete 2DA tables with background loading and virtual scrolling
- Render compiled and uncompiled MDL geometry with archive textures, inspect model metadata, and extract readable strings
- Compile ASCII MDLs or decompile binary MDLs without launching Neverwinter Nights
- Filter all, compiled, or uncompiled models directly from the Resource Tree
- Reopen archives quickly from the remembered recent-files list
- Automatically find Steam, GOG, and Beamdog NWN installations, or remember a manually selected installation directory
- Remembered compact mode that hides the resource tree and details panes
- Search and type-to-select, sortable columns, multi-selection, drag files in or out, and keyboard shortcuts
- Export one or several selected resources from the right-click menu
- Export selected resources with Ctrl+E
- Copy, cut, and paste resources through the Linux file clipboard with Ctrl+C/Ctrl+X/Ctrl+V
- Confirm resource conflicts individually or choose Replace All/Skip All during multi-file imports
- Select every visible resource with Ctrl+A
- Navigate with Up/Down, extend ranges with Shift+Up/Down, or add marked items with Ctrl+Up/Down

## Build

Install a current stable Rust toolchain, then run:

```bash
cargo build --release
```

The binary will be at `target/release/aurora-hak-explorer`.

Letter-suffixed releases such as **1.3.9b** use Cargo build metadata
(`1.3.9+b`) internally. The About dialog and packaging scripts derive the public
version from Cargo by removing the `+` separator.

## Format scope

HAK, ERF, MOD, and SAV are variations of BioWare's ERF container. V1.0 uses 16-byte resource names and is used by NWN/NWN:EE. V1.1 uses 32-byte names and is used by NWN2. ERF V1.x uses 32-bit offsets, so an archive cannot exceed 4 GiB. BioWare BIFF V1 (`.bif`) archives can be browsed, previewed, and extracted; because standalone BIF files contain no resource names, entries use NWN Explorer-compatible names such as `res107.mdl`. BIF archives are opened read-only.

2DA previews load and validate the whole resource in a cancellable background
job, then draw only visible rows and columns. The preview keeps one file buffer
and an eight-byte range per row, rather than allocating a string for every cell.
It supports up to **500,000 data rows, 256 MiB of file data, and 256 columns**
(plus Row ID), with a 4 KiB cell limit and a 1 MiB line limit. All limits apply
together; exceeding one reports an error instead of silently truncating the
table. These are preview budgets, not restrictions on archive storage or export.
Short rows remain inspectable; extra cells are shown in additional columns with
a warning. Quoted cells, blank lines, legacy text bytes, and `DEFAULT:` lines
are supported. Only the current preview is cached, and selection changes cancel
obsolete work before another large resource is loaded.

The 256 MiB budget accommodates a deterministic 400,000-row fixture with 35
appearance-style columns and padded rows (about 200 MiB), leaving the row index
under 4 MiB. To reproduce its load, retained-memory, and headless egui scrolling
measurements without keeping a large fixture in the repository, run:

```bash
cargo test --locked --release benchmark_400k_row_preview -- --ignored --nocapture
```

The benchmark generates a temporary file and removes it afterward. Its frame
timings cover egui layout, interaction, and shape generation, not GPU rendering
or native window-system latency; Linux also reports process resident memory.

## License

Author and copyright © 2026 Winternite.

Licensed under the GNU General Public License, version 3 or later. See [LICENSE](LICENSE).
