# vulkano-shaders, without the compiler

`vulkano-shaders` 0.35.0 from crates.io (MIT or Apache-2.0), patched in through `[patch.crates-io]`.

The original compiles GLSL with `shaderc`, a C++ project that is archived and that every build had to make. This one reads only SPIR-V: of the options
`src`, `path`, `define`, `include`, `vulkan_version` and `spirv_version` nothing is left, and `bytes` works as in the original. The Rust types come from the
SPIR-V as before: `structs.rs` is unchanged. `cargo xtask shaders` makes the SPIR-V.

Goes as soon as a release of Vulkano has no `shaderc`: nothing that uses the macro has to change for that.
