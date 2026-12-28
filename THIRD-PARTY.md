# Third-party software

Scanner Map is under the MIT licence. It is built from the packages below, each under its own licence.

**LAME** (through `mp3lame-encoder` and `mp3lame-sys`) makes the MP3 files and is under the GNU LGPL, version 3 or later here. It is compiled into the program.
Scanner Map's complete source is available, so you can change LAME and build the program again with your version: see "Building it yourself" in the README.
Its licence: <https://www.gnu.org/licenses/lgpl-3.0.html>. LAME: <https://lame.sourceforge.io>.

**FDK AAC** (through `fdk-aac` and `fdk-aac-sys`) makes the M4A files. It is compiled into the program; its licence is at the end of this file.

whisper.cpp and llama.cpp (MIT) and the speech and AI models are not part of the program. It downloads them when you choose them, under their own licences. The same goes for cloudflared (Apache-2.0), which runs a Cloudflare tunnel for whoever turns one on.

## (Apache-2.0 OR MIT) AND BSD-3-Clause

[encoding_rs](https://github.com/hsivonen/encoding_rs) 0.8.44

## (MIT OR Apache-2.0)

[@maplibre/mlt](https://www.npmjs.com/package/@maplibre/mlt) 1.6.1

## (MIT OR Apache-2.0) AND Unicode-3.0

[unicode-ident](https://github.com/dtolnay/unicode-ident) 1.0.27

## 0BSD OR MIT OR Apache-2.0

[adler2](https://github.com/oyvindln/adler2) 2.0.1

## Apache-2.0

[ab_glyph](https://github.com/alexheretic/ab-glyph) 0.2.33, [ab_glyph_rasterizer](https://github.com/alexheretic/ab-glyph) 0.1.10, [core-models](https://github.com/cryspen/libcrux) 0.0.5, [hax-lib](https://github.com/hacspec/hax) 0.3.6, [hax-lib-macros](https://github.com/hacspec/hax) 0.3.6, [hax-lib-macros-types](https://github.com/hacspec/hax) 0.3.6, [include-flate](https://github.com/SOF3/include-flate.git) 0.3.5, [include-flate-codegen](https://github.com/SOF3/include-flate.git) 0.3.5, [include-flate-compress](https://github.com/SOF3/include-flate.git) 0.3.5, [libcrux-aead](https://github.com/cryspen/libcrux) 0.0.7, [libcrux-aesgcm](https://github.com/cryspen/libcrux) 0.0.7, [libcrux-chacha20poly1305](https://github.com/cryspen/libcrux) 0.0.7, [libcrux-curve25519](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-ecdh](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-hacl-rs](https://github.com/cryspen/libcrux) 0.0.4, [libcrux-hkdf](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-hmac](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-intrinsics](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-kem](https://github.com/cryspen/libcrux) 0.0.7, [libcrux-macros](https://github.com/cryspen/libcrux) 0.0.3, [libcrux-ml-kem](https://github.com/cryspen/libcrux) 0.0.8, [libcrux-p256](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-platform](https://github.com/cryspen/libcrux) 0.0.3, [libcrux-poly1305](https://github.com/cryspen/libcrux) 0.0.5, [libcrux-secrets](https://github.com/cryspen/libcrux) 0.0.5, [libcrux-sha2](https://github.com/cryspen/libcrux) 0.0.6, [libcrux-sha3](https://github.com/cryspen/libcrux) 0.0.8, [libcrux-traits](https://github.com/cryspen/libcrux) 0.0.6, [owned_ttf_parser](https://github.com/alexheretic/owned-ttf-parser) 0.25.3, [rusty_pool](https://github.com/robinfriedli/rusty_pool) 0.7.0, [sync_wrapper](https://github.com/Actyx/sync_wrapper) 1.0.3, [zopfli](https://github.com/zopfli-rs/zopfli) 0.8.4

## Apache-2.0 / MIT

[fnv](https://github.com/servo/rust-fnv) 1.0.7

## Apache-2.0 AND ISC

[ring](https://github.com/briansmith/ring) 0.17.14

## Apache-2.0 OR BSL-1.0

[ryu](https://github.com/dtolnay/ryu) 1.0.23

## Apache-2.0 OR ISC OR MIT

[hyper-rustls](https://github.com/rustls/hyper-rustls) 0.27.11, [rustls](https://github.com/rustls/rustls) 0.22.4, [rustls](https://github.com/rustls/rustls) 0.23.49, [rustls-native-certs](https://github.com/rustls/rustls-native-certs) 0.8.5

## Apache-2.0 OR MIT

[aes-gcm](https://github.com/RustCrypto/AEADs) 0.10.3, [aes-gcm](https://github.com/RustCrypto/AEADs) 0.11.1, [atomic-waker](https://github.com/smol-rs/atomic-waker) 1.1.2, [autocfg](https://github.com/cuviper/autocfg) 1.5.2, [base16ct](https://github.com/RustCrypto/formats/tree/master/base16ct) 0.2.0, [base16ct](https://github.com/RustCrypto/formats) 1.0.0, [base64ct](https://github.com/RustCrypto/formats) 1.8.3, [chacha20](https://github.com/RustCrypto/stream-ciphers) 0.9.1, [chacha20poly1305](https://github.com/RustCrypto/AEADs/tree/master/chacha20poly1305) 0.10.1, [cmov](https://github.com/RustCrypto/utils) 0.5.4, [codepage](https://github.com/hsivonen/codepage) 0.1.3, [const-oid](https://github.com/RustCrypto/formats) 0.10.3, [const-oid](https://github.com/RustCrypto/formats/tree/master/const-oid) 0.9.6, [crypto-bigint](https://github.com/RustCrypto/crypto-bigint) 0.5.5, [crypto-bigint](https://github.com/RustCrypto/crypto-bigint) 0.7.12, [ctutils](https://github.com/RustCrypto/utils) 0.4.9, [der](https://github.com/RustCrypto/formats/tree/master/der) 0.7.10, [der](https://github.com/RustCrypto/formats) 0.8.3, [ecdsa](https://github.com/RustCrypto/signatures/tree/master/ecdsa) 0.16.9, [ecdsa](https://github.com/RustCrypto/signatures) 0.17.1, [ed25519](https://github.com/RustCrypto/signatures/tree/master/ed25519) 2.2.3, [elliptic-curve](https://github.com/RustCrypto/traits/tree/master/elliptic-curve) 0.13.8, [elliptic-curve](https://github.com/RustCrypto/traits) 0.14.3, [equivalent](https://github.com/indexmap-rs/equivalent) 1.0.3, [fastrand](https://github.com/smol-rs/fastrand) 2.5.0, [ghash](https://github.com/RustCrypto/universal-hashes) 0.5.1, [ghash](https://github.com/RustCrypto/universal-hashes) 0.6.0, [idna_adapter](https://github.com/hsivonen/idna_adapter) 1.2.2, [indexmap](https://github.com/indexmap-rs/indexmap) 2.15.0, [k256](https://github.com/RustCrypto/elliptic-curves/tree/master/k256) 0.13.4, [multiversion_no_op](https://github.com/hsivonen/multiversion_no_op) 1.0.0, [no_std_io2](https://github.com/wcampbell0x2a/no-std-io2) 0.9.4, [nohash-hasher](https://github.com/paritytech/nohash-hasher) 0.2.0, [ntapi](https://github.com/MSxDOS/ntapi) 0.4.3, [p256](https://github.com/RustCrypto/elliptic-curves/tree/master/p256) 0.13.2, [p256](https://github.com/RustCrypto/elliptic-curves) 0.14.0, [p384](https://github.com/RustCrypto/elliptic-curves/tree/master/p384) 0.13.1, [pem-rfc7468](https://github.com/RustCrypto/formats/tree/master/pem-rfc7468) 0.7.0, [pem-rfc7468](https://github.com/RustCrypto/formats) 1.0.0, [pin-project](https://github.com/taiki-e/pin-project) 1.2.0, [pin-project-internal](https://github.com/taiki-e/pin-project) 1.2.0, [pin-project-lite](https://github.com/taiki-e/pin-project-lite) 0.2.19, [pkcs8](https://github.com/RustCrypto/formats/tree/master/pkcs8) 0.10.2, [pkcs8](https://github.com/RustCrypto/formats) 0.11.0, [poly1305](https://github.com/RustCrypto/universal-hashes) 0.8.0, [polyval](https://github.com/RustCrypto/universal-hashes) 0.6.2, [polyval](https://github.com/RustCrypto/universal-hashes) 0.7.3, [portable-atomic](https://github.com/taiki-e/portable-atomic) 1.15.0, [portable-atomic-util](https://github.com/taiki-e/portable-atomic-util) 0.2.8, [primefield](https://github.com/RustCrypto/elliptic-curves) 0.14.0, [primeorder](https://github.com/RustCrypto/elliptic-curves/tree/master/primeorder) 0.13.6, [primeorder](https://github.com/RustCrypto/elliptic-curves) 0.14.0, [rfc6979](https://github.com/RustCrypto/signatures/tree/master/rfc6979) 0.4.0, [rfc6979](https://github.com/RustCrypto/signatures) 0.6.0, [rustc-hash](https://github.com/rust-lang/rustc-hash) 2.1.5, [sec1](https://github.com/RustCrypto/formats/tree/master/sec1) 0.7.3, [sec1](https://github.com/RustCrypto/formats) 0.8.1, [secrecy](https://github.com/iqlusioninc/crates/tree/main/secrecy) 0.8.0, [serdect](https://github.com/RustCrypto/formats) 0.4.3, [signature](https://github.com/RustCrypto/traits/tree/master/signature) 2.2.0, [signature](https://github.com/RustCrypto/traits) 3.0.0, [simd_cesu8](https://github.com/seancroach/simd_cesu8) 1.2.1, [spki](https://github.com/RustCrypto/formats/tree/master/spki) 0.7.3, [spki](https://github.com/RustCrypto/formats) 0.8.1, [tls_codec](https://github.com/RustCrypto/formats) 0.4.2, [tls_codec_derive](https://github.com/RustCrypto/formats) 0.4.2, [utf8_iter](https://github.com/hsivonen/utf8_iter) 1.1.0, [utf8parse](https://github.com/alacritty/vte) 0.2.2, [utf_types](https://github.com/hsivonen/utf_types) 1.0.0, [uuid](https://github.com/uuid-rs/uuid) 1.30.0, [wnaf](https://github.com/RustCrypto/elliptic-curves) 0.14.1, [zeroize](https://github.com/RustCrypto/utils) 1.9.2, [zeroize_derive](https://github.com/RustCrypto/utils) 1.5.0

## Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT

[linux-raw-sys](https://github.com/sunfishcode/linux-raw-sys) 0.12.1, [rustix](https://github.com/bytecodealliance/rustix) 1.1.7, [wasi](https://github.com/bytecodealliance/wasi) 0.11.1+wasi-snapshot-preview1, [wasip2](https://github.com/bytecodealliance/wasi-rs) 1.0.4+wasi-0.2.12, [wit-bindgen](https://github.com/bytecodealliance/wit-bindgen) 0.57.1

## Apache-2.0/MIT

[flume](https://github.com/zesterer/flume) 0.11.1, [parking_lot](https://github.com/Amanieu/parking_lot) 0.11.2, [parking_lot_core](https://github.com/Amanieu/parking_lot) 0.8.6

## BSD-2-Clause

[@mapbox/tiny-sdf](https://www.npmjs.com/package/@mapbox/tiny-sdf) 2.3.0, [@mapbox/unitbezier](https://www.npmjs.com/package/@mapbox/unitbezier) 1.0.0, [arrayref](https://github.com/droundy/arrayref) 0.3.9

## BSD-2-Clause OR Apache-2.0 OR MIT

[zerocopy](https://github.com/google/zerocopy) 0.8.66, [zerocopy-derive](https://github.com/google/zerocopy) 0.8.66

## BSD-3-Clause

[@mapbox/vector-tile](https://www.npmjs.com/package/@mapbox/vector-tile) 3.0.0, [curve25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek) 4.1.3, [ed25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek/tree/main/ed25519-dalek) 2.2.0, [instant](https://github.com/sebcrozet/instant) 0.1.13, [maplibre-gl](https://www.npmjs.com/package/maplibre-gl) 6.23.1, [pbf](https://www.npmjs.com/package/pbf) 5.2.1, [sha1_smol](https://github.com/mitsuhiko/sha1-smol) 1.0.1, [subtle](https://github.com/dalek-cryptography/subtle) 2.6.1, [tiny-skia](https://github.com/RazrFalcon/tiny-skia) 0.11.4, [tiny-skia-path](https://github.com/RazrFalcon/tiny-skia/tree/master/path) 0.11.4, [x25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek/tree/main/x25519-dalek) 2.0.1, [zstd](https://github.com/gyscos/zstd-rs) 0.14.6, [zstd-safe](https://github.com/gyscos/zstd-rs) 8.5.0

## BSD-3-Clause AND BSD-2-Clause

[zstd-sys](https://github.com/gyscos/zstd-rs) 2.2.1+zstd.1.6.0

## CC0-1.0 OR MIT-0 OR Apache-2.0

[constant_time_eq](https://codeberg.org/cesarb/constant_time_eq) 0.6.2, [dunce](https://gitlab.com/kornelski/dunce) 1.0.5

## CDLA-Permissive-2.0

[webpki-root-certs](https://github.com/rustls/webpki-roots) 1.0.12, [webpki-roots](https://github.com/rustls/webpki-roots) 0.26.11, [webpki-roots](https://github.com/rustls/webpki-roots) 1.0.12

## ISC

[@mapbox/point-geometry](https://www.npmjs.com/package/@mapbox/point-geometry) 1.1.0, [@maplibre/geojson-vt](https://www.npmjs.com/package/@maplibre/geojson-vt) 7.1.1, [@maplibre/maplibre-gl-style-spec](https://www.npmjs.com/package/@maplibre/maplibre-gl-style-spec) 27.7.0, [discortp](https://github.com/FelixMcFelix/discortp.git) 0.6.0, [earcut](https://www.npmjs.com/package/earcut) 3.3.0, [ego-tree](https://github.com/rust-scraper/ego-tree) 0.11.1, [kdbush](https://www.npmjs.com/package/kdbush) 4.1.0, [potpack](https://www.npmjs.com/package/potpack) 2.1.0, [quickselect](https://www.npmjs.com/package/quickselect) 3.0.0, [rustls-webpki](https://github.com/rustls/webpki) 0.102.8, [rustls-webpki](https://github.com/rustls/webpki) 0.103.17, [scraper](https://github.com/rust-scraper/scraper) 0.29.0, [serenity](https://github.com/serenity-rs/serenity.git) 0.12.5, [serenity-voice-model](https://github.com/serenity-rs/serenity.git) 0.3.0, [songbird](https://github.com/serenity-rs/songbird.git) 0.6.1, [stream_lib](https://github.com/Erk-/rsget/tree/master/stream_lib) 0.5.2, [tinyqueue](https://www.npmjs.com/package/tinyqueue) 3.0.0, [twilight-gateway](https://github.com/twilight-rs/twilight.git) 0.17.1, [twilight-gateway-queue](https://github.com/twilight-rs/twilight.git) 0.17.0, [twilight-model](https://github.com/twilight-rs/twilight.git) 0.17.1, [typemap_rev](https://github.com/bdashore3/typemap_rev) 0.3.0, [untrusted](https://github.com/briansmith/untrusted) 0.9.0

## ISC AND (Apache-2.0 OR ISC)

[aws-lc-rs](https://github.com/aws/aws-lc-rs) 1.20.0

## ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)

[aws-lc-sys](https://github.com/aws/aws-lc-rs) 0.48.0

## LGPL-3.0

[mp3lame-encoder](https://github.com/DoumanAsh/mp3lame-encoder) 0.3.0, [mp3lame-sys](https://github.com/DoumanAsh/mp3lame-sys) 0.2.1

## MIT

[@mapbox/jsonlint-lines-primitives](https://www.npmjs.com/package/@mapbox/jsonlint-lines-primitives) 2.0.3, [@maplibre/vt-pbf](https://www.npmjs.com/package/@maplibre/vt-pbf) 4.3.5, [@types/geojson](https://www.npmjs.com/package/@types/geojson) 7946.0.16, [axum](https://github.com/tokio-rs/axum) 0.8.9, [axum-core](https://github.com/tokio-rs/axum) 0.5.6, [bcrypt](https://github.com/Keats/rust-bcrypt) 0.17.1, [bidi-js](https://www.npmjs.com/package/bidi-js) 1.1.0, [bytes](https://github.com/tokio-rs/bytes) 1.12.2, [calamine](https://github.com/tafia/calamine) 0.41.0, [cfb](https://github.com/mdsteele/rust-cfb) 0.17.0, [cfg_aliases](https://github.com/katharostech/cfg_aliases) 0.2.2, [convert_case](https://github.com/rutrum/convert-case) 0.4.0, [darling](https://github.com/TedDriggs/darling) 0.10.2, [darling_core](https://github.com/TedDriggs/darling) 0.10.2, [darling_macro](https://github.com/TedDriggs/darling) 0.10.2, [data-encoding](https://github.com/ia0/data-encoding) 2.11.1, [davey](https://github.com/Snazzah/davey) 0.1.5, [derive_more](https://github.com/JelteF/derive_more) 0.99.20, [derive_more](https://github.com/JelteF/derive_more) 2.1.1, [derive_more-impl](https://github.com/JelteF/derive_more) 2.1.1, [extended](https://github.com/depp/extended-rs) 0.1.0, [fdk-aac](https://github.com/haileys/fdk-aac-rs) 0.8.0, [fdk-aac-sys](https://github.com/haileys/fdk-aac-rs) 0.5.0, [fluvio-wasm-timer](https://github.com/tomaka/wasm-timer) 0.2.5, [generic-array](https://github.com/fizyk20/generic-array.git) 0.14.7, [gl-matrix](https://www.npmjs.com/package/gl-matrix) 3.4.4, [h2](https://github.com/hyperium/h2) 0.4.21, [http-body](https://github.com/hyperium/http-body) 1.1.0, [http-body-util](https://github.com/hyperium/http-body) 0.1.5, [hyper](https://github.com/hyperium/hyper) 1.13.1, [hyper-util](https://github.com/hyperium/hyper-util) 0.1.22, [json-stringify-pretty-compact](https://www.npmjs.com/package/json-stringify-pretty-compact) 4.0.0, [libflate](https://github.com/sile/libflate) 2.3.3, [libflate_lz77](https://github.com/sile/libflate) 2.3.0, [libopus_sys](https://github.com/cijiugechu/libopus_sys.git) 0.3.3, [libsqlite3-sys](https://github.com/rusqlite/rusqlite) 0.35.0, [loom](https://github.com/tokio-rs/loom) 0.5.6, [matchers](https://github.com/hawkw/matchers) 0.2.0, [mime_guess](https://github.com/abonander/mime_guess) 2.0.5, [minimist](https://www.npmjs.com/package/minimist) 1.2.8, [minisign-verify](https://github.com/jedisct1/rust-minisign-verify) 0.2.5, [mio](https://github.com/tokio-rs/mio) 1.2.6, [multer](https://github.com/rwf2/multer) 3.1.0, [murmurhash-js](https://www.npmjs.com/package/murmurhash-js) 1.0.0, [new_debug_unreachable](https://github.com/mbrubeck/rust-debug-unreachable) 1.0.6, [nix](https://github.com/nix-rust/nix) 0.32.0, [no-std-net](https://github.com/dunmatt/no-std-net) 0.6.0, [nu-ansi-term](https://github.com/nushell/nu-ansi-term) 0.50.3, [openmls](https://github.com/openmls/openmls/) 0.8.3, [openmls_basic_credential](https://github.com/openmls/openmls/tree/main/basic_credential) 0.5.0, [openmls_memory_storage](https://github.com/openmls/openmls/tree/main/memory_storage) 0.5.0, [openmls_rust_crypto](https://github.com/openmls/openmls/tree/main/openmls_rust_crypto) 0.5.1, [openmls_traits](https://github.com/openmls/openmls/tree/main/traits) 0.5.0, [ordered-float](https://github.com/reem/rust-ordered-float) 2.10.1, [patricia_tree](https://github.com/sile/patricia_tree) 0.8.0, [phf](https://github.com/rust-phf/rust-phf) 0.14.0, [phf_codegen](https://github.com/rust-phf/rust-phf) 0.14.0, [phf_generator](https://github.com/rust-phf/rust-phf) 0.14.0, [phf_macros](https://github.com/rust-phf/rust-phf) 0.14.0, [phf_shared](https://github.com/rust-phf/rust-phf) 0.14.0, [precomputed-hash](https://github.com/emilio/precomputed-hash) 0.1.1, [protocol-buffers-schema](https://www.npmjs.com/package/protocol-buffers-schema) 3.6.1, [quick-xml](https://github.com/tafia/quick-xml) 0.38.4, [quick-xml](https://github.com/tafia/quick-xml) 0.42.0, [realfft](https://github.com/HEnquist/realfft) 3.5.1, [redox_syscall](https://gitlab.redox-os.org/redox-os/syscall) 0.2.16, [redox_syscall](https://gitlab.redox-os.org/redox-os/syscall) 0.5.18, [redox_syscall](https://gitlab.redox-os.org/redox-os/kernel) 0.9.5, [require-from-string](https://www.npmjs.com/package/require-from-string) 2.0.2, [rubato](https://github.com/HEnquist/rubato) 0.16.2, [rusqlite](https://github.com/rusqlite/rusqlite) 0.37.0, [rust-embed](https://pyrossh.dev/repos/rust-embed) 8.14.0, [rust-embed-impl](https://pyrossh.dev/repos/rust-embed) 8.14.0, [rust-embed-utils](https://pyrossh.dev/repos/rust-embed) 8.14.0, [schannel](https://github.com/steffengy/schannel-rs) 0.1.31, [serde-aux](https://github.com/iddm/serde-aux) 4.7.0, [serde-value](https://github.com/arcnmx/serde-value) 0.7.0, [serde_cow](https://github.com/GnomedDev/serde_cow) 0.1.2, [sharded-slab](https://github.com/hawkw/sharded-slab) 0.1.7, [simd-adler32](https://github.com/mcountryman/simd-adler32) 0.3.10, [slab](https://github.com/tokio-rs/slab) 0.4.12, [spin](https://github.com/mvdnes/spin-rs.git) 0.10.1, [spin](https://github.com/mvdnes/spin-rs.git) 0.9.9, [strict-num](https://github.com/RazrFalcon/strict-num) 0.1.1, [strsim](https://github.com/rapidfuzz/strsim-rs) 0.11.1, [strsim](https://github.com/dguo/strsim-rs) 0.9.3, strum 0.17.1, strum_macros 0.17.1, [synstructure](https://github.com/mystor/synstructure) 0.14.0, [sysinfo](https://github.com/GuillaumeGomez/sysinfo) 0.37.2, [tokio](https://github.com/tokio-rs/tokio) 1.55.0, [tokio-macros](https://github.com/tokio-rs/tokio) 2.7.2, [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) 0.21.0, [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) 0.26.2, [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) 0.28.0, [tokio-tungstenite](https://github.com/snapview/tokio-tungstenite) 0.29.0, [tokio-util](https://github.com/tokio-rs/tokio) 0.7.20, [tokio-websockets](https://github.com/Gelbpunkt/tokio-websockets/) 0.11.4, [tokio-websockets](https://github.com/Gelbpunkt/tokio-websockets/) 0.13.4, [tower](https://github.com/tower-rs/tower) 0.5.3, [tower-http](https://github.com/tower-rs/tower-http) 0.6.11, [tower-layer](https://github.com/tower-rs/tower) 0.3.3, [tower-service](https://github.com/tower-rs/tower) 0.3.3, [tracing](https://github.com/tokio-rs/tracing) 0.1.45, [tracing-attributes](https://github.com/tokio-rs/tracing) 0.1.32, [tracing-core](https://github.com/tokio-rs/tracing) 0.1.37, [tracing-futures](https://github.com/tokio-rs/tracing) 0.2.5, [tracing-log](https://github.com/tokio-rs/tracing) 0.2.0, [tracing-subscriber](https://github.com/tokio-rs/tracing) 0.3.24, [try-lock](https://github.com/seanmonstar/try-lock) 0.2.5, [uqr](https://www.npmjs.com/package/uqr) 0.1.3, [valuable](https://github.com/tokio-rs/valuable) 0.1.1, [want](https://github.com/seanmonstar/want) 0.3.2, [winnow](https://github.com/winnow-rs/winnow) 0.7.15, [winnow](https://github.com/winnow-rs/winnow) 1.0.5, [winreg](https://github.com/gentoo90/winreg-rs) 0.55.0, [zip](https://github.com/zip-rs/zip2) 9.10.1, [zmij](https://github.com/dtolnay/zmij) 1.0.23, [zustand](https://www.npmjs.com/package/zustand) 5.1.1

## MIT AND BSD-3-Clause

[matchit](https://github.com/ibraheemdev/matchit) 0.8.4

## MIT OR Apache-2.0

[aead](https://github.com/RustCrypto/traits) 0.5.2, [aead](https://github.com/RustCrypto/traits) 0.6.1, [aes](https://github.com/RustCrypto/block-ciphers) 0.8.4, [aes](https://github.com/RustCrypto/block-ciphers) 0.9.4, [allocator-api2](https://github.com/zakarumych/allocator-api2) 0.2.22, [android_system_properties](https://github.com/nical/android_system_properties) 0.1.7, [anstream](https://github.com/rust-cli/anstyle.git) 1.0.1, [anstyle](https://github.com/rust-cli/anstyle.git) 1.0.15, [anstyle-parse](https://github.com/rust-cli/anstyle.git) 1.0.1, [anstyle-query](https://github.com/rust-cli/anstyle.git) 1.1.6, [anstyle-wincon](https://github.com/rust-cli/anstyle.git) 3.0.12, [anyhow](https://github.com/dtolnay/anyhow) 1.0.105, [argon2](https://github.com/RustCrypto/password-hashes/tree/master/argon2) 0.5.3, [arrayvec](https://github.com/bluss/arrayvec) 0.7.9, [async-compression](https://github.com/Nullus157/async-compression) 0.4.55, [async-trait](https://github.com/dtolnay/async-trait) 0.1.92, [atoi_simd](https://github.com/RoDmitry/atoi_simd) 0.18.1, [base64](https://github.com/marshallpierce/rust-base64) 0.22.1, [base64](https://github.com/marshallpierce/rust-base64) 0.23.1, [bitflags](https://github.com/bitflags/bitflags) 2.13.2, [blake2](https://github.com/RustCrypto/hashes) 0.10.6, [block-buffer](https://github.com/RustCrypto/utils) 0.10.4, [block-buffer](https://github.com/RustCrypto/utils) 0.12.3, [blowfish](https://github.com/RustCrypto/block-ciphers) 0.9.1, [bumpalo](https://github.com/fitzgen/bumpalo) 3.20.4, [cc](https://github.com/rust-lang/cc-rs) 1.16.0, [cfg-if](https://github.com/rust-lang/cfg-if) 1.0.5, [chacha20](https://github.com/RustCrypto/stream-ciphers) 0.10.2, [chrono](https://github.com/chronotope/chrono) 0.4.46, [cipher](https://github.com/RustCrypto/traits) 0.4.4, [cipher](https://github.com/RustCrypto/traits) 0.5.3, [clap](https://github.com/clap-rs/clap) 4.6.10, [clap_builder](https://github.com/clap-rs/clap) 4.6.10, [clap_derive](https://github.com/clap-rs/clap) 4.6.9, [clap_lex](https://github.com/clap-rs/clap) 1.1.2, [cmake](https://github.com/rust-lang/cmake-rs) 0.1.58, [colorchoice](https://github.com/rust-cli/anstyle.git) 1.0.6, [compression-codecs](https://github.com/Nullus157/async-compression) 0.4.50, [compression-core](https://github.com/Nullus157/async-compression) 0.4.34, [cookie](https://github.com/SergioBenitez/cookie-rs) 0.18.4, [cookie_store](https://github.com/pfernie/cookie_store) 0.22.1, [core-foundation](https://github.com/servo/core-foundation-rs) 0.10.1, [core-foundation-sys](https://github.com/servo/core-foundation-rs) 0.8.7, [cpubits](https://github.com/RustCrypto/utils) 0.1.1, [cpufeatures](https://github.com/RustCrypto/utils) 0.2.17, [cpufeatures](https://github.com/RustCrypto/utils) 0.3.2, [crc-fast](https://github.com/awesomized/crc-fast-rust) 1.10.0, [crc32fast](https://github.com/srijs/rust-crc32fast) 1.5.6, [crossbeam-channel](https://github.com/crossbeam-rs/crossbeam) 0.5.17, [crossbeam-deque](https://github.com/crossbeam-rs/crossbeam) 0.8.8, [crossbeam-epoch](https://github.com/crossbeam-rs/crossbeam) 0.9.21, [crossbeam-utils](https://github.com/crossbeam-rs/crossbeam) 0.8.23, [crypto-common](https://github.com/RustCrypto/traits) 0.1.7, [crypto-common](https://github.com/RustCrypto/traits) 0.2.2, [ctr](https://github.com/RustCrypto/block-modes) 0.10.1, [ctr](https://github.com/RustCrypto/block-modes) 0.9.2, [dary_heap](https://github.com/hanmertens/dary_heap) 0.3.9, [debug_unsafe](https://github.com/RoDmitry/debug_unsafe) 0.1.4, [deranged](https://github.com/jhpratt/deranged) 0.5.9, [digest](https://github.com/RustCrypto/traits) 0.10.7, [digest](https://github.com/RustCrypto/traits) 0.11.3, [displaydoc](https://github.com/yaahc/displaydoc) 0.2.7, [document-features](https://github.com/slint-ui/document-features) 0.2.12, [dtoa](https://github.com/dtolnay/dtoa) 1.0.11, [ece-native](https://github.com/leotaku/web-push-native) 0.6.0, [either](https://github.com/rayon-rs/either) 1.19.0, [enum-map](https://codeberg.org/xfix/enum-map) 2.7.3, [enum-map-derive](https://codeberg.org/xfix/enum-map) 0.17.0, [errno](https://github.com/lambda-fairy/rust-errno) 0.3.15, [fast-float2](https://github.com/Alexhuszagh/fast-float-rust) 0.2.4, [fdeflate](https://github.com/image-rs/fdeflate) 0.3.7, [find-msvc-tools](https://github.com/rust-lang/cc-rs) 0.1.18, [flate2](https://github.com/rust-lang/flate2-rs) 1.1.11, [form_urlencoded](https://github.com/servo/rust-url) 1.2.3, [fs4](https://github.com/al8n/fs4-rs) 0.13.1, [futures](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-channel](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-core](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-executor](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-io](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-macro](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-sink](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-task](https://github.com/rust-lang/futures-rs) 0.3.34, [futures-util](https://github.com/rust-lang/futures-rs) 0.3.34, [getrandom](https://github.com/rust-random/getrandom) 0.2.17, [getrandom](https://github.com/rust-random/getrandom) 0.3.4, [getrandom](https://github.com/rust-random/getrandom) 0.4.4, [hashbrown](https://github.com/rust-lang/hashbrown) 0.15.5, [hashbrown](https://github.com/rust-lang/hashbrown) 0.16.1, [hashbrown](https://github.com/rust-lang/hashbrown) 0.17.2, [hashlink](https://github.com/kyren/hashlink) 0.10.0, [heck](https://github.com/withoutboats/heck) 0.3.3, [heck](https://github.com/withoutboats/heck) 0.5.0, [hermit-abi](https://github.com/hermit-os/hermit-rs) 0.5.3, [hex](https://github.com/KokaKiwi/rust-hex) 0.4.3, [hex-literal](https://github.com/RustCrypto/utils) 0.3.4, [hkdf](https://github.com/RustCrypto/KDFs/) 0.12.4, [hkdf](https://github.com/RustCrypto/KDFs/) 0.13.0, [hls_m3u8](https://github.com/sile/hls_m3u8) 0.4.2, [hmac](https://github.com/RustCrypto/MACs) 0.12.1, [hmac](https://github.com/RustCrypto/MACs) 0.13.0, [html5ever](https://github.com/servo/html5ever) 0.40.1, [http](https://github.com/hyperium/http) 1.6.0, [httparse](https://github.com/seanmonstar/httparse) 1.10.1, [httpdate](https://github.com/pyfisch/httpdate) 1.0.4, [hybrid-array](https://github.com/RustCrypto/hybrid-array) 0.4.16, [iana-time-zone](https://github.com/strawlab/iana-time-zone) 0.1.65, [iana-time-zone-haiku](https://github.com/strawlab/iana-time-zone) 0.1.2, [idna](https://github.com/servo/rust-url/) 1.1.0, [inout](https://github.com/RustCrypto/utils) 0.1.4, [inout](https://github.com/RustCrypto/utils) 0.2.6, [ipnet](https://github.com/krisprice/ipnet) 2.12.3, [is_terminal_polyfill](https://github.com/polyfill-rs/is_terminal_polyfill) 1.70.2, [itertools](https://github.com/rust-itertools/itertools) 0.15.0, [itoa](https://github.com/dtolnay/itoa) 1.0.19, [jni](https://github.com/jni-rs/jni-rs) 0.22.5, [jni-macros](https://github.com/jni-rs/jni-rs) 0.22.5, [jni-sys](https://github.com/jni-rs/jni-sys) 0.4.1, [jni-sys-macros](https://github.com/jni-rs/jni-sys) 0.4.1, [jobserver](https://github.com/rust-lang/jobserver-rs) 0.1.36, [js-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys) 0.3.108, [lazy_static](https://github.com/rust-lang-nursery/lazy-static.rs) 1.5.1, [libc](https://github.com/rust-lang/libc) 0.2.192, [litrs](https://github.com/LukasKalbertodt/litrs) 1.1.0, [lock_api](https://github.com/Amanieu/parking_lot) 0.4.14, [lock_api](https://github.com/Amanieu/parking_lot) 0.5.0, [log](https://github.com/rust-lang/log) 0.4.35, [markup5ever](https://github.com/servo/html5ever) 0.40.0, [md-5](https://github.com/RustCrypto/hashes) 0.11.0, [mime](https://github.com/hyperium/mime) 0.3.18, [nonmax](https://github.com/LPGhatguy/nonmax) 0.5.5, [num-bigint](https://github.com/rust-num/num-bigint) 0.4.8, [num-complex](https://github.com/rust-num/num-complex) 0.4.6, [num-conv](https://github.com/jhpratt/num-conv) 0.2.2, [num-derive](https://github.com/rust-num/num-derive) 0.4.2, [num-integer](https://github.com/rust-num/num-integer) 0.1.47, [num-traits](https://github.com/rust-num/num-traits) 0.2.19, [num_cpus](https://github.com/seanmonstar/num_cpus) 1.17.0, [once_cell](https://github.com/matklad/once_cell) 1.21.4, [once_cell_polyfill](https://github.com/polyfill-rs/once_cell_polyfill) 1.70.2, [opaque-debug](https://github.com/RustCrypto/utils) 0.3.1, [openssl-probe](https://github.com/rustls/openssl-probe) 0.2.2, [parking_lot](https://github.com/Amanieu/parking_lot) 0.12.5, [parking_lot](https://github.com/Amanieu/parking_lot) 0.13.0, [parking_lot_core](https://github.com/Amanieu/parking_lot) 0.10.0, [parking_lot_core](https://github.com/Amanieu/parking_lot) 0.9.12, [password-hash](https://github.com/RustCrypto/traits/tree/master/password-hash) 0.5.0, [pastey](https://github.com/as1100k/pastey) 0.2.4, [pbkdf2](https://github.com/RustCrypto/password-hashes/tree/master/pbkdf2) 0.12.2, [percent-encoding](https://github.com/servo/rust-url/) 2.3.2, [pin-utils](https://github.com/rust-lang/pin-utils) 0.1.1, [pkg-config](https://github.com/rust-lang/pkg-config-rs) 0.3.34, [png](https://github.com/image-rs/image-png) 0.17.16, [powerfmt](https://github.com/jhpratt/powerfmt) 0.2.1, [ppv-lite86](https://github.com/cryptocorrosion/cryptocorrosion) 0.2.21, [primal-check](https://github.com/huonw/primal) 0.3.4, [proc-macro-error-attr2](https://github.com/GnomedDev/proc-macro-error-2) 2.0.0, [proc-macro-error-attr3](https://github.com/gamma0987/proc-macro-error3) 3.2.0, [proc-macro-error2](https://github.com/GnomedDev/proc-macro-error-2) 2.0.1, [proc-macro-error3](https://github.com/gamma0987/proc-macro-error3) 3.2.0, [proc-macro2](https://github.com/dtolnay/proc-macro2) 1.0.107, [quinn](https://github.com/quinn-rs/quinn) 0.11.12, [quinn-proto](https://github.com/quinn-rs/quinn) 0.11.19, [quinn-udp](https://github.com/quinn-rs/quinn) 0.5.16, [quote](https://github.com/dtolnay/quote) 1.0.47, [rand](https://github.com/rust-random/rand) 0.10.5, [rand](https://github.com/rust-random/rand) 0.8.8, [rand](https://github.com/rust-random/rand) 0.9.5, [rand_chacha](https://github.com/rust-random/rngs) 0.10.1, [rand_chacha](https://github.com/rust-random/rand) 0.3.1, [rand_chacha](https://github.com/rust-random/rand) 0.9.0, [rand_core](https://github.com/rust-random/rand_core) 0.10.1, [rand_core](https://github.com/rust-random/rand) 0.6.4, [rand_core](https://github.com/rust-random/rand) 0.9.5, [rand_pcg](https://github.com/rust-random/rngs) 0.10.3, [rayon](https://github.com/rayon-rs/rayon) 1.12.0, [rayon-core](https://github.com/rayon-rs/rayon) 1.13.0, [regex](https://github.com/rust-lang/regex) 1.13.2, [regex-automata](https://github.com/rust-lang/regex) 0.4.19, [regex-syntax](https://github.com/rust-lang/regex) 0.8.12, [reqwest](https://github.com/seanmonstar/reqwest) 0.12.28, [reqwest](https://github.com/seanmonstar/reqwest) 0.13.5, [rle-decode-fast](https://github.com/WanzenBug/rle-decode-helper) 1.0.3, [rustc_version](https://github.com/djc/rustc-version-rs) 0.4.1, [rustfft](https://github.com/ejmahler/RustFFT) 6.4.1, [rustls-pki-types](https://github.com/rustls/pki-types) 1.16.0, [rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier) 0.7.1, [rustls-platform-verifier-android](https://github.com/rustls/rustls-platform-verifier) 0.2.0, [rustversion](https://github.com/dtolnay/rustversion) 1.0.23, [salsa20](https://github.com/RustCrypto/stream-ciphers) 0.10.2, [scopeguard](https://github.com/bluss/scopeguard) 1.2.0, [scrypt](https://github.com/RustCrypto/password-hashes/tree/master/scrypt) 0.11.0, [security-framework](https://github.com/kornelski/rust-security-framework) 3.7.0, [security-framework-sys](https://github.com/kornelski/rust-security-framework) 2.17.0, [semver](https://github.com/dtolnay/semver) 1.0.28, [serde](https://github.com/serde-rs/serde) 1.0.230, [serde_bytes](https://github.com/serde-rs/bytes) 0.11.19, [serde_core](https://github.com/serde-rs/serde) 1.0.230, [serde_derive](https://github.com/serde-rs/serde) 1.0.230, [serde_json](https://github.com/serde-rs/json) 1.0.157, [serde_path_to_error](https://github.com/dtolnay/path-to-error) 0.1.20, [serde_repr](https://github.com/dtolnay/serde-repr) 0.1.21, [serde_spanned](https://github.com/toml-rs/toml) 1.1.3, [servo_arc](https://github.com/servo/stylo) 0.5.0, [sha1](https://github.com/RustCrypto/hashes) 0.10.7, [sha2](https://github.com/RustCrypto/hashes) 0.10.9, [sha2](https://github.com/RustCrypto/hashes) 0.11.3, [shlex](https://github.com/comex/rust-shlex) 2.0.1, [shorthand](https://github.com/Luro02/shorthand) 0.1.1, [signal-hook-registry](https://github.com/vorner/signal-hook) 1.4.9, [simdutf8](https://github.com/rusticstuff/simdutf8) 0.1.5, [siphasher](https://github.com/jedisct1/rust-siphash) 1.0.6, [smallvec](https://github.com/smallvec/smallvec) 1.16.7, [socket2](https://github.com/rust-lang/socket2) 0.5.10, [socket2](https://github.com/rust-lang/socket2) 0.6.7, [stable_deref_trait](https://github.com/storyyeller/stable_deref_trait) 1.2.1, [strength_reduce](http://github.com/ejmahler/strength_reduce) 0.2.4, [string_cache](https://github.com/servo/string-cache) 0.11.0, [string_cache_codegen](https://github.com/servo/string-cache) 0.11.2, [syn](https://github.com/dtolnay/syn) 1.0.109, [syn](https://github.com/dtolnay/syn) 2.0.119, [syn](https://github.com/dtolnay/syn) 3.0.10, [tar](https://github.com/composefs/tar-rs) 0.4.47, [tempfile](https://github.com/Stebalien/tempfile) 3.27.0, [tendril](https://github.com/servo/html5ever) 0.5.1, [thiserror](https://github.com/dtolnay/thiserror) 1.0.69, [thiserror](https://github.com/dtolnay/thiserror) 2.0.24, [thiserror-impl](https://github.com/dtolnay/thiserror) 1.0.69, [thiserror-impl](https://github.com/dtolnay/thiserror) 2.0.24, [thread_local](https://github.com/Amanieu/thread_local-rs) 1.1.10, [time](https://github.com/time-rs/time) 0.3.55, [time-core](https://github.com/time-rs/time) 0.1.9, [time-macros](https://github.com/time-rs/time) 0.2.32, [tokio-rustls](https://github.com/rustls/tokio-rustls) 0.26.6, [toml](https://github.com/toml-rs/toml) 0.9.12+spec-1.1.0, [toml_datetime](https://github.com/toml-rs/toml) 0.7.5+spec-1.1.0, [toml_parser](https://github.com/toml-rs/toml) 1.1.7+spec-1.1.0, [toml_writer](https://github.com/toml-rs/toml) 1.2.0+spec-1.1.0, [transpose](https://github.com/ejmahler/transpose) 0.2.3, [ttf-parser](https://github.com/harfbuzz/ttf-parser) 0.25.1, [tungstenite](https://github.com/snapview/tungstenite-rs) 0.21.0, [tungstenite](https://github.com/snapview/tungstenite-rs) 0.26.2, [tungstenite](https://github.com/snapview/tungstenite-rs) 0.28.0, [tungstenite](https://github.com/snapview/tungstenite-rs) 0.29.0, [typed-path](https://github.com/chipsenkbeil/typed-path) 0.13.0, [typenum](https://github.com/paholg/typenum) 1.20.1, [unicase](https://github.com/seanmonstar/unicase) 2.10.0, [unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) 1.14.0, [universal-hash](https://github.com/RustCrypto/traits) 0.5.1, [universal-hash](https://github.com/RustCrypto/traits) 0.6.1, [url](https://github.com/servo/rust-url) 2.5.9, [utf-8](https://github.com/SimonSapin/rust-utf8) 0.7.6, [wasm-bindgen](https://github.com/wasm-bindgen/wasm-bindgen) 0.2.131, [wasm-bindgen-futures](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures) 0.4.81, [wasm-bindgen-macro](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro) 0.2.131, [wasm-bindgen-macro-support](https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support) 0.2.131, [wasm-bindgen-shared](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared) 0.2.131, [wasm-streams](https://github.com/MattiasBuelens/wasm-streams/) 0.4.2, [wasm-streams](https://github.com/MattiasBuelens/wasm-streams/) 0.5.0, [web-push-native](https://github.com/leotaku/web-push-native) 0.6.0, [web-sys](https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys) 0.3.108, [web-time](https://github.com/daxpedda/web-time) 1.1.0, [web_atoms](https://github.com/servo/html5ever) 0.3.0, [windows](https://github.com/microsoft/windows-rs) 0.48.0, [windows](https://github.com/microsoft/windows-rs) 0.61.3, [windows-collections](https://github.com/microsoft/windows-rs) 0.2.0, [windows-core](https://github.com/microsoft/windows-rs) 0.61.2, [windows-future](https://github.com/microsoft/windows-rs) 0.2.1, [windows-implement](https://github.com/microsoft/windows-rs) 0.60.2, [windows-interface](https://github.com/microsoft/windows-rs) 0.59.3, [windows-link](https://github.com/microsoft/windows-rs) 0.1.3, [windows-link](https://github.com/microsoft/windows-rs) 0.100.0, [windows-link](https://github.com/microsoft/windows-rs) 0.101.0, [windows-link](https://github.com/microsoft/windows-rs) 0.2.1, [windows-numerics](https://github.com/microsoft/windows-rs) 0.2.0, [windows-result](https://github.com/microsoft/windows-rs) 0.3.4, [windows-strings](https://github.com/microsoft/windows-rs) 0.4.2, [windows-sys](https://github.com/microsoft/windows-rs) 0.101.0, [windows-sys](https://github.com/microsoft/windows-rs) 0.52.0, [windows-sys](https://github.com/microsoft/windows-rs) 0.59.0, [windows-sys](https://github.com/microsoft/windows-rs) 0.61.2, [windows-targets](https://github.com/microsoft/windows-rs) 0.48.5, [windows-targets](https://github.com/microsoft/windows-rs) 0.52.6, [windows-threading](https://github.com/microsoft/windows-rs) 0.1.0, [windows_aarch64_gnullvm](https://github.com/microsoft/windows-rs) 0.48.5, [windows_aarch64_gnullvm](https://github.com/microsoft/windows-rs) 0.52.6, [windows_aarch64_msvc](https://github.com/microsoft/windows-rs) 0.48.5, [windows_aarch64_msvc](https://github.com/microsoft/windows-rs) 0.52.6, [windows_i686_gnu](https://github.com/microsoft/windows-rs) 0.48.5, [windows_i686_gnu](https://github.com/microsoft/windows-rs) 0.52.6, [windows_i686_gnullvm](https://github.com/microsoft/windows-rs) 0.52.6, [windows_i686_msvc](https://github.com/microsoft/windows-rs) 0.48.5, [windows_i686_msvc](https://github.com/microsoft/windows-rs) 0.52.6, [windows_x86_64_gnu](https://github.com/microsoft/windows-rs) 0.48.5, [windows_x86_64_gnu](https://github.com/microsoft/windows-rs) 0.52.6, [windows_x86_64_gnullvm](https://github.com/microsoft/windows-rs) 0.48.5, [windows_x86_64_gnullvm](https://github.com/microsoft/windows-rs) 0.52.6, [windows_x86_64_msvc](https://github.com/microsoft/windows-rs) 0.48.5, [windows_x86_64_msvc](https://github.com/microsoft/windows-rs) 0.52.6, [xattr](https://github.com/Stebalien/xattr) 1.7.0

## MIT OR Apache-2.0 OR BSD-1-Clause

[fiat-crypto](https://github.com/mit-plv/fiat-crypto) 0.2.9

## MIT OR Apache-2.0 OR LGPL-2.1-or-later

[r-efi](https://github.com/r-efi/r-efi) 5.3.0, [r-efi](https://github.com/r-efi/r-efi) 7.2.0

## MIT OR Apache-2.0 OR Zlib

[lru-slab](https://github.com/Ralith/lru-slab) 0.1.3

## MIT OR Zlib OR Apache-2.0

[miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) 0.8.9, [miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) 0.9.1

## MIT/Apache-2.0

[bitflags](https://github.com/bitflags/bitflags) 1.3.2, [core_detect](https://github.com/thomcc/core_detect) 1.0.0, [curve25519-dalek-derive](https://github.com/dalek-cryptography/curve25519-dalek) 0.1.1, [derivative](https://github.com/mcarton/rust-derivative) 2.2.0, [derive_builder](https://github.com/colin-kiegel/rust-derive-builder) 0.9.0, [derive_builder_core](https://github.com/colin-kiegel/rust-derive-builder) 0.9.0, [fallible-iterator](https://github.com/sfackler/rust-fallible-iterator) 0.3.0, [fallible-streaming-iterator](https://github.com/sfackler/fallible-streaming-iterator) 0.1.9, [ff](https://github.com/zkcrypto/ff) 0.13.1, [ff](https://github.com/zkcrypto/ff) 0.14.0, [filetime](https://github.com/alexcrichton/filetime) 0.2.30, [generator](https://github.com/Xudong-Huang/generator-rs.git) 0.7.5, [group](https://github.com/zkcrypto/group) 0.13.0, [group](https://github.com/zkcrypto/group) 0.14.0, [ident_case](https://github.com/TedDriggs/ident_case) 1.0.1, [object_store](https://github.com/apache/arrow-rs-object-store) 0.14.3, [opus2](https://github.com/cijiugechu/opus2) 0.4.0, [pnet_base](https://github.com/libpnet/libpnet) 0.34.0, [pnet_macros](https://github.com/libpnet/libpnet) 0.34.0, [pnet_macros_support](https://github.com/libpnet/libpnet) 0.34.0, [psl-types](https://github.com/addr-rs/psl-types) 2.0.11, [publicsuffix](https://github.com/rushmorem/publicsuffix) 2.3.0, [ringbuf](https://github.com/agerasev/ringbuf.git) 0.4.8, [scoped-tls](https://github.com/alexcrichton/scoped-tls) 1.0.1, [serde_urlencoded](https://github.com/nox/serde_urlencoded) 0.7.1, [stable-vec](https://github.com/LukasKalbertodt/stable-vec) 0.4.3, [streamcatcher](https://github.com/FelixMcFelix/streamcatcher.git) 1.0.1, [tokio-rustls](https://github.com/rustls/tokio-rustls) 0.25.0, [vcpkg](https://github.com/mcgoo/vcpkg-rs) 0.2.15, [version_check](https://github.com/SergioBenitez/version_check) 0.9.5, [winapi](https://github.com/retep998/winapi-rs) 0.3.9, [winapi-i686-pc-windows-gnu](https://github.com/retep998/winapi-rs) 0.4.0, [winapi-x86_64-pc-windows-gnu](https://github.com/retep998/winapi-rs) 0.4.0

## MPL-2.0

[cssparser](https://github.com/servo/rust-cssparser) 0.38.0, [cssparser-macros](https://github.com/servo/rust-cssparser) 0.7.1, [dtoa-short](https://github.com/upsuper/dtoa-short) 0.3.5, [hpke-rs](https://github.com/cryspen/hpke-rs) 0.6.1, [hpke-rs-crypto](https://github.com/cryspen/hpke-rs) 0.6.1, [hpke-rs-libcrux](https://github.com/cryspen/hpke-rs) 0.6.1, [hpke-rs-rust-crypto](https://github.com/cryspen/hpke-rs) 0.6.1, [selectors](https://github.com/servo/stylo) 0.41.0, [symphonia](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-bundle-flac](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-bundle-mp3](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-codec-aac](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-codec-adpcm](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-codec-pcm](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-codec-vorbis](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-core](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-format-isomp4](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-format-ogg](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-format-riff](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-metadata](https://github.com/pdeljanov/Symphonia) 0.5.5, [symphonia-utils-xiph](https://github.com/pdeljanov/Symphonia) 0.5.5

## OFL-1.1

[@fontsource/b612-mono](https://www.npmjs.com/package/@fontsource/b612-mono) 6.0.0, [@fontsource/barlow](https://www.npmjs.com/package/@fontsource/barlow) 6.0.0, [@fontsource/barlow-condensed](https://www.npmjs.com/package/@fontsource/barlow-condensed) 6.0.0

## Unicode-3.0

[icu_collections](https://github.com/unicode-org/icu4x) 2.4.0, [icu_locale_core](https://github.com/unicode-org/icu4x) 2.4.0, [icu_normalizer](https://github.com/unicode-org/icu4x) 2.4.0, [icu_normalizer_data](https://github.com/unicode-org/icu4x) 2.4.0, [icu_properties](https://github.com/unicode-org/icu4x) 2.4.0, [icu_properties_data](https://github.com/unicode-org/icu4x) 2.4.0, [icu_provider](https://github.com/unicode-org/icu4x) 2.4.0, [litemap](https://github.com/unicode-org/icu4x) 0.8.3, [potential_utf](https://github.com/unicode-org/icu4x) 0.1.6, [tinystr](https://github.com/unicode-org/icu4x) 0.8.5, [writeable](https://github.com/unicode-org/icu4x) 0.6.4, [yoke](https://github.com/unicode-org/icu4x) 0.8.4, [yoke-derive](https://github.com/unicode-org/icu4x) 0.8.4, [zerofrom](https://github.com/unicode-org/icu4x) 0.1.8, [zerofrom-derive](https://github.com/unicode-org/icu4x) 0.1.8, [zerotrie](https://github.com/unicode-org/icu4x) 0.2.5, [zerovec](https://github.com/unicode-org/icu4x) 0.11.9, [zerovec-derive](https://github.com/unicode-org/icu4x) 0.11.7

## Unlicense OR MIT

[aho-corasick](https://github.com/BurntSushi/aho-corasick) 1.1.5, [byteorder](https://github.com/BurntSushi/byteorder) 1.5.1, [jiff](https://github.com/BurntSushi/jiff) 0.2.46, [jiff-core](https://github.com/BurntSushi/jiff) 0.1.8, [jiff-static](https://github.com/BurntSushi/jiff) 0.2.46, [jiff-tzdb](https://github.com/BurntSushi/jiff) 0.1.10, [jiff-tzdb-platform](https://github.com/BurntSushi/jiff) 0.1.3, [memchr](https://github.com/BurntSushi/memchr) 2.8.4, [winapi-util](https://github.com/BurntSushi/winapi-util) 0.1.11

## Unlicense OR MIT OR Apache-2.0

[from_map](https://github.com/Luro02/shorthand) 0.1.0, [hashmap_derive](https://github.com/Luro02/shorthand) 0.1.0

## Unlicense/MIT

[csv](https://github.com/BurntSushi/rust-csv) 1.4.0, [csv-core](https://github.com/BurntSushi/rust-csv) 0.1.13, [same-file](https://github.com/BurntSushi/same-file) 1.0.6, [walkdir](https://github.com/BurntSushi/walkdir) 2.5.1

## Zlib

[adler32](https://github.com/remram44/adler32-rs) 1.2.0, [foldhash](https://github.com/orlp/foldhash) 0.1.5, [foldhash](https://github.com/orlp/foldhash) 0.2.0, [nanorand](https://github.com/Absolucy/nanorand-rs) 0.7.0, [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) 0.6.10

## Zlib OR Apache-2.0 OR MIT

[bytemuck](https://github.com/Lokathor/bytemuck) 1.25.2, [objc2-core-foundation](https://github.com/madsmtm/objc2) 0.3.2, [objc2-io-kit](https://github.com/madsmtm/objc2) 0.3.2, [tinyvec](https://github.com/Lokathor/tinyvec) 1.13.3

## FDK AAC Codec Library

```text
Software License for The Fraunhofer FDK AAC Codec Library for Android

© Copyright  1995 - 2018 Fraunhofer-Gesellschaft zur Förderung der angewandten
Forschung e.V. All rights reserved.

 1.    INTRODUCTION
The Fraunhofer FDK AAC Codec Library for Android ("FDK AAC Codec") is software
that implements the MPEG Advanced Audio Coding ("AAC") encoding and decoding
scheme for digital audio. This FDK AAC Codec software is intended to be used on
a wide variety of Android devices.

AAC's HE-AAC and HE-AAC v2 versions are regarded as today's most efficient
general perceptual audio codecs. AAC-ELD is considered the best-performing
full-bandwidth communications codec by independent studies and is widely
deployed. AAC has been standardized by ISO and IEC as part of the MPEG
specifications.

Patent licenses for necessary patent claims for the FDK AAC Codec (including
those of Fraunhofer) may be obtained through Via Licensing
(www.vialicensing.com) or through the respective patent owners individually for
the purpose of encoding or decoding bit streams in products that are compliant
with the ISO/IEC MPEG audio standards. Please note that most manufacturers of
Android devices already license these patent claims through Via Licensing or
directly from the patent owners, and therefore FDK AAC Codec software may
already be covered under those patent licenses when it is used for those
licensed purposes only.

Commercially-licensed AAC software libraries, including floating-point versions
with enhanced sound quality, are also available from Fraunhofer. Users are
encouraged to check the Fraunhofer website for additional applications
information and documentation.

2.    COPYRIGHT LICENSE

Redistribution and use in source and binary forms, with or without modification,
are permitted without payment of copyright license fees provided that you
satisfy the following conditions:

You must retain the complete text of this software license in redistributions of
the FDK AAC Codec or your modifications thereto in source code form.

You must retain the complete text of this software license in the documentation
and/or other materials provided with redistributions of the FDK AAC Codec or
your modifications thereto in binary form. You must make available free of
charge copies of the complete source code of the FDK AAC Codec and your
modifications thereto to recipients of copies in binary form.

The name of Fraunhofer may not be used to endorse or promote products derived
from this library without prior written permission.

You may not charge copyright license fees for anyone to use, copy or distribute
the FDK AAC Codec software or your modifications thereto.

Your modified versions of the FDK AAC Codec must carry prominent notices stating
that you changed the software and the date of any change. For modified versions
of the FDK AAC Codec, the term "Fraunhofer FDK AAC Codec Library for Android"
must be replaced by the term "Third-Party Modified Version of the Fraunhofer FDK
AAC Codec Library for Android."

3.    NO PATENT LICENSE

NO EXPRESS OR IMPLIED LICENSES TO ANY PATENT CLAIMS, including without
limitation the patents of Fraunhofer, ARE GRANTED BY THIS SOFTWARE LICENSE.
Fraunhofer provides no warranty of patent non-infringement with respect to this
software.

You may use this FDK AAC Codec software or modifications thereto only for
purposes that are authorized by appropriate patent licenses.

4.    DISCLAIMER

This FDK AAC Codec software is provided by Fraunhofer on behalf of the copyright
holders and contributors "AS IS" and WITHOUT ANY EXPRESS OR IMPLIED WARRANTIES,
including but not limited to the implied warranties of merchantability and
fitness for a particular purpose. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
CONTRIBUTORS BE LIABLE for any direct, indirect, incidental, special, exemplary,
or consequential damages, including but not limited to procurement of substitute
goods or services; loss of use, data, or profits, or business interruption,
however caused and on any theory of liability, whether in contract, strict
liability, or tort (including negligence), arising in any way out of the use of
this software, even if advised of the possibility of such damage.

5.    CONTACT INFORMATION

Fraunhofer Institute for Integrated Circuits IIS
Attention: Audio and Multimedia Departments - FDK AAC LL
Am Wolfsmantel 33
91058 Erlangen, Germany

www.iis.fraunhofer.de/amm
amm-info@iis.fraunhofer.de
```
