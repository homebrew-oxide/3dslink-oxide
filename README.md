# 3dslink-oxide

[![Sponsor](https://img.shields.io/badge/Sponsor-DevYukine-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/DevYukine)

Sends homebrew to a Nintendo 3DS over the network, a Rust version of [3dslink](https://github.com/devkitPro/3dslink).

[Install](#install) · [Quick start](#quick-start) · [Differences](#differences-from-3dslink)

## Supported features

| Area | What is there |
| --- | --- |
| Search | Finds a waiting console by broadcast on UDP port 17491 |
| Upload | Sends a 3DSX, compressed, with its arguments |
| Output | Prints what the program sends back (`-s`) |

## Install

You need [rustup](https://rustup.rs/). It reads `rust-toolchain.toml` and installs the toolchain that the project names.

```sh
# 3dslink, into ~/.cargo/bin
cargo install --locked --git https://github.com/homebrew-oxide/3dslink-oxide link3ds
```

## Quick start

Start the homebrew menu on the console and press Y, so that it waits for a program.

```sh
# find the console and send the program
3dslink game.3dsx

# name the console, pass arguments to the program and show its output
3dslink -a 192.168.1.20 -s game.3dsx level2
```

The console starts the file as `sdmc:/3ds/game.3dsx`. A program built with [libctru-oxide](https://github.com/homebrew-oxide/libctru-oxide) sends its output back with `ctru::link::Link::redirect`.

## Options

| Option | Use it to |
| --- | --- |
| `-a`, `--address HOST` | Name the console instead of searching for it |
| `-r`, `--retries N` | Ask more often than 10 times while searching |
| `-0`, `--arg0 TEXT` | Set the first argument of the program |
| `-s`, `--server` | Wait for output of the program after the upload |
| `-h`, `--help` and `-v`, `--version` | Show help or the version |

## Differences from 3dslink

The names, sizes, content and arguments that go over the network are the same. This was compared against a test server on the computer, not against a real console.

| Case | Here |
| --- | --- |
| Compressed bytes | Differ, because another zlib implementation makes them. They unpack to the same file |
| The console refuses a file | The reason is printed. The original prints nothing |
| Answer to the last search request | Counts. The original ignores it |

## Development

```sh
cargo test
```

The protocol is in the library of `crates/link3ds`.

## Built with

- **[flate2](https://crates.io/crates/flate2)** compresses the upload.

## Contributing

Issues and changes are welcome. Run `cargo test` and `cargo clippy` first, and write commit messages as [Conventional Commits](https://www.conventionalcommits.org).

## License

[GPL-3.0](LICENSE), as the original.

## Acknowledgments

[3dslink](https://github.com/devkitPro/3dslink) by Dave Murphy and the devkitPro contributors.
