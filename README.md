# printwire-label-gui

**English** · [Русский](README.ru.md)

Desktop label designer for **MXW01 / FunPrint** BLE thermal printers. No browser,
HTML or JavaScript: edit a product label, see the exact 203 dpi preview, save a
PNG, or print it directly over BLE.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<p align="center">
  <img src="assets/gui.png" alt="printwire-label-gui with a live 50x30 mm label" width="900">
</p>

## Features

- Product label with name, specifications, serial number and QR code.
- Label sizes: 50×30, 40×30 and 30×20 mm.
- Paper type: continuous roll or die-cut labels with gaps.
- Live preview at native printer resolution, scaled with nearest-neighbor.
- `Ctrl+S` saves `labels/<serial>.png` without a printer.
- `Ctrl+P` connects to the first MXW01 and prints the current label.
- In continuous mode copies are sent as one raster job, so the printer's end
  feed is paid once per batch. In gap mode each copy is a separate job, letting
  the printer advance to the next label.
- Optional printer address/MAC; empty means BLE autodiscovery.
- Automatic text wrapping and shrinking; no manual pixel positioning.
- Character-set independent rendering via an embedded Go font.

The app uses the Rust driver from
[`printwire-rs`](https://github.com/softovick/printwire-rs). The driver handles
BLE discovery, status, battery, image conversion, paper sizes and print jobs.

## Requirements

- Rust 1.86 or newer.
- Linux BLE dependencies:

```bash
sudo apt install libdbus-1-dev pkg-config bluez
sudo systemctl enable --now bluetooth
```

- An MXW01 / FunPrint printer for direct printing. Designing and saving a PNG
  works without one.

## Build and run

```bash
cargo run --release
```

The window opens directly; there is no local HTTP server.

## Usage

1. Fill in the product fields.
2. Pick the paper type, label size and number of copies.
3. Check the live preview.
4. Press **Сохранить PNG** (`Ctrl+S`) and/or **Печать** (`Ctrl+P`).

Before printing, close **FunPrint** on the phone: the printer accepts one BLE
connection at a time. Align the first label under the head by hand.

## Checks

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

The tests cover all three label sizes, ink presence, overflow rejection,
over-dense QR rejection and empty required fields. CI does not access BLE.

## Releases

Releases are tag-driven. The tag must match `Cargo.toml`:

```bash
git tag -a v0.1.0 -m "v0.1.0"
git push origin v0.1.0
```

The `Release` workflow builds Linux x86_64, Windows x86_64, macOS Apple
Silicon and Intel archives, adds `SHA256SUMS`, and publishes a GitHub Release.

## Limitations

- Firmware `1.9.3.1.2` feeds about 30 mm after every print job, even with mode
  `0x01`, 4bpp, and `feed = -1`. A single label still leaves that gap; continuous
  batches amortize it. This is printer behavior, not layout padding.
- Gap mode sends no dedicated paper-type BLE command; it prints one job per
  label and relies on the printer's own feed. Align the first label by hand.
- Physical printing on a real printer was not part of the automated checks.
- Close FunPrint on the phone before printing from the PC.
- Specifications use a multiline editor; every line is rendered separately.

## License

MIT — see [LICENSE](LICENSE). The embedded Go font is covered by
[assets/LICENSE-Go-Font.txt](assets/LICENSE-Go-Font.txt).
