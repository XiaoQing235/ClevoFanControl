# Third-party components

The x64 rewrite uses Rust dependencies pinned in `Cargo.lock`. Copies of the dependencies' available license/notice files are in `licenses/`, including build dependencies for reproducibility.

- fltk-rs, fltk-sys and cfltk are distributed under the MIT License. ClevoFanControl is based in part on the work of the [FLTK project](https://www.fltk.org/). The bundled FLTK library uses LGPL with the static-linking exceptions in `licenses/FLTK-COPYING.txt`. FLTK also includes PNG, JPEG and zlib code. Their notices are included.
- serde, serde_json, windows-sys, libloading, sha2, regex and their transitive dependencies retain their upstream notices. Refer to the versioned files in `licenses/`.
- Git history contains legacy C++ source, inherited icons and vendor binaries. The current project's Apache 2.0 license applies to the current project's own code and artwork.
- InsydeDCHU.dll and AcpiBridge.sys are installed separately by the manufacturer's Control Center package. They are proprietary and are **not** included in the new release archive. This application only locates and calls supported installed binaries.

The fltk-rs 1.5.23 `fltk-bundled` build mechanism supplies the FLTK binary. The exact Rust dependency graph is locked in `Cargo.lock`. A distributable package consists of the executable, `LICENSE`, README, this notice and the `licenses/` directory.
