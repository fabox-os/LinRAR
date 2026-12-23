# sevenz

The library LinRAR reads and writes `.7z` archives with. It is
[sevenz-rust2](https://github.com/hasenbanck/sevenz-rust2) 0.29.0, under the Apache License 2.0
(see [LICENSE](LICENSE)), with these changes by LinRAR:

- Deflate64 decoding and encoding (`codec/deflate64.rs` is new)
- writing BCJ2, which the original could only read

Changed files say so in their first line.
