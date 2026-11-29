# Third-party material in Sandiq

Sandiq itself is released under the MIT License (see `LICENSE`). It includes or
embeds the following material under its own terms.

## keepass-rs 0.17.0 — `third_party/keepass/`

- Source: https://github.com/sseemayer/keepass-rs (crate `keepass` 0.17.0 on crates.io)
- License: MIT, Copyright (c) 2019 Stefan Seemayer — full text in `third_party/keepass/LICENSE`
- Modified by Sandiq; every change is listed in `third_party/keepass/SANDIQ_PATCHES.md`.

## EFF Large Wordlist — `crates/sandiq-core/data/eff_large_wordlist.txt`

- Used by the passphrase generator ("words separated by dashes").
- © Electronic Frontier Foundation, https://www.eff.org/dice
- License: Creative Commons Attribution 3.0 United States (CC BY 3.0 US),
  https://creativecommons.org/licenses/by/3.0/us/
- The file holds the 7 776 words of the list without the dice numbers (as shipped by
  the `xkcdpass` package, file `eff-long`). Sandiq does not use the four words that
  contain a hyphen.

## Public Suffix List — compiled in through the `psl` crate

- Used to decide which addresses belong to the same site for browser autofill.
- Data from https://publicsuffix.org/, Mozilla Public License 2.0,
  https://mozilla.org/MPL/2.0/ — the source of the list is available at that address.

## Other dependencies

Rust crates are pinned in `Cargo.lock`, npm packages in `app/package-lock.json` and
`extension/package-lock.json`; each is used under its own license (mostly MIT,
Apache-2.0, BSD, ISC). Release builds that ship binaries (the macOS app, the browser
extension) must carry these notices; generate them for a release with, for example,
`cargo about generate` (Rust) and `npx license-checker --production` (npm).
