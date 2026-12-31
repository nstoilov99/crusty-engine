//! Reads compiled shaders (SPIR-V) and makes Rust code of them: `load`, which gives the shader
//! module, and a struct for each block of the shader. The compiler of the original is left out;
//! README.md says why.
//!
//! ```ignore
//! mod vs {
//!     vulkano_shaders::shader! { bytes: "src/shaders/spirv/thing.vert.spv" }
//! }
//! ```
//!
//! `shaders: { first: { ty: "compute", bytes: ".." }, .. }` reads several, which share their
//! structs. `root_path_env`, `generate_structs`, `custom_derives`, `linalg_type` and `dump` are
//! as in the original: <https://docs.rs/vulkano-shaders/0.35.0>.

#![recursion_limit = "1024"]

use foldhash::HashMap;
use proc_macro2::{Span, TokenStream};
use quote::quote;
use std::{env, fs, mem, path::Path};
use structs::TypeRegistry;
use syn::{
    braced, bracketed,
    parse::{Parse, ParseStream, Result},
    parse_macro_input, parse_quote, Error, Ident, LitBool, LitStr, Path as SynPath, Token,
};

mod codegen;
mod structs;

#[proc_macro]
pub fn shader(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = parse_macro_input!(input as MacroInput);

    shader_inner(input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn shader_inner(mut input: MacroInput) -> Result<TokenStream> {
    let (root, relative_path_error_msg) = match input.root_path_env.as_ref() {
        None => (
            env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()),
            "to your Cargo.toml".to_owned(),
        ),
        Some(root_path_env) => {
            let root = match env::var(root_path_env.value()) {
                Ok(e) => e,
                Err(e) => {
                    bail!(
                        root_path_env,
                        "failed to fetch environment variable: {e}; typical parameters are \
                        `OUT_DIR` to gather results from your build script, or left default to \
                        search relative to your Cargo.toml",
                    )
                }
            };
            let env = root_path_env.value();
            let error = format!("to the path `{root}` specified by the env variable `{env:?}`");
            (root, error)
        }
    };

    let root_path = Path::new(&root);
    let shaders = mem::take(&mut input.shaders); // yoink

    let mut shaders_code = Vec::with_capacity(shaders.len());
    let mut types_code = Vec::with_capacity(shaders.len());
    let mut type_registry = TypeRegistry::default();

    for (name, path) in shaders {
        let full_path = root_path.join(path.value());

        if !full_path.is_file() {
            bail!(
                path,
                "file `{full_path:?}` was not found, note that the path must be relative \
                        {relative_path_error_msg}",
            );
        }

        let bytes = fs::read(&full_path)
            .or_else(|err| bail!(path, "failed to read source `{full_path:?}`: {err}"))?;

        let words = vulkano::shader::spirv::bytes_to_words(&bytes)
            .or_else(|err| bail!(path, "failed to read source `{full_path:?}`: {err}"))?;

        let includes = vec![full_path.into_os_string().into_string().unwrap()];

        let (code, types) =
            codegen::reflect(&input, path, name, &words, includes, &mut type_registry)?;
        shaders_code.push(code);
        types_code.push(types);
    }

    let result = quote! {
        #( #shaders_code )*
        #( #types_code )*
    };

    if input.dump.value {
        println!("{}", result);
        bail!(input.dump, "`shader!` Rust codegen dumped");
    }

    Ok(result)
}

struct MacroInput {
    root_path_env: Option<LitStr>,
    shaders: HashMap<String, LitStr>,
    generate_structs: bool,
    custom_derives: Vec<SynPath>,
    linalg_type: LinAlgType,
    dump: LitBool,
}

impl MacroInput {
    #[cfg(test)]
    fn empty() -> Self {
        MacroInput {
            root_path_env: None,
            shaders: HashMap::default(),
            generate_structs: true,
            custom_derives: Vec::new(),
            linalg_type: LinAlgType::default(),
            dump: LitBool::new(false, Span::call_site()),
        }
    }
}

/// What `ty` can be.
const STAGES: [&str; 14] = [
    "vertex",
    "tess_ctrl",
    "tess_eval",
    "geometry",
    "task",
    "mesh",
    "fragment",
    "compute",
    "raygen",
    "anyhit",
    "closesthit",
    "miss",
    "intersection",
    "callable",
];

impl Parse for MacroInput {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mut root_path_env = None;
        let mut shaders = HashMap::default();
        let mut generate_structs = None;
        let mut custom_derives = None;
        let mut linalg_type = None;
        let mut dump = None;

        fn parse_bytes(output: &mut Option<LitStr>, input: ParseStream<'_>) -> Result<()> {
            let lit = input.parse::<LitStr>()?;
            if output.is_some() {
                bail!(lit, "field `bytes` is already defined");
            }
            *output = Some(lit);
            Ok(())
        }

        while !input.is_empty() {
            let field_ident = input.parse::<Ident>()?;
            input.parse::<Token![:]>()?;
            let field = field_ident.to_string();

            match field.as_str() {
                "bytes" => {
                    if shaders.len() > 1 || (shaders.len() == 1 && !shaders.contains_key("")) {
                        bail!(
                            field_ident,
                            "only one of `bytes` or `shaders` can be defined"
                        );
                    }

                    parse_bytes(shaders.entry(String::new()).or_default(), input)?;
                }
                "shaders" => {
                    if !shaders.is_empty() {
                        bail!(
                            field_ident,
                            "only one of `bytes` or `shaders` can be defined",
                        );
                    }

                    let in_braces;
                    braced!(in_braces in input);

                    while !in_braces.is_empty() {
                        let name_ident = in_braces.parse::<Ident>()?;
                        let name = name_ident.to_string();

                        if shaders.contains_key(&name) {
                            bail!(name_ident, "shader entry `{name}` is already defined");
                        }

                        in_braces.parse::<Token![:]>()?;

                        let in_shader_definition;
                        braced!(in_shader_definition in in_braces);
                        let mut stage = None;

                        while !in_shader_definition.is_empty() {
                            let field_ident = in_shader_definition.parse::<Ident>()?;
                            in_shader_definition.parse::<Token![:]>()?;
                            let field = field_ident.to_string();

                            match field.as_str() {
                                "bytes" => parse_bytes(
                                    shaders.entry(name.clone()).or_default(),
                                    &in_shader_definition,
                                )?,
                                // Asked for as in the original, though the SPIR-V says it.
                                "ty" => {
                                    let lit = in_shader_definition.parse::<LitStr>()?;
                                    if stage.is_some() {
                                        bail!(lit, "field `ty` is already defined");
                                    }
                                    if !STAGES.contains(&lit.value().as_str()) {
                                        bail!(lit, "expected one of {STAGES:?}");
                                    }
                                    stage = Some(lit);
                                }
                                field => bail!(
                                    field_ident,
                                    "expected `bytes` or `ty` as a field, found `{field}`",
                                ),
                            }

                            if !in_shader_definition.is_empty() {
                                in_shader_definition.parse::<Token![,]>()?;
                            }
                        }

                        if !in_braces.is_empty() {
                            in_braces.parse::<Token![,]>()?;
                        }

                        if shaders.get(&name).is_none_or(Option::is_none) {
                            bail!(name_ident, "please specify the `bytes` of shader `{name}`");
                        }
                        if stage.is_none() {
                            bail!(name_ident, "please specify the `ty` of shader `{name}`");
                        }
                    }

                    if shaders.is_empty() {
                        bail!("at least one shader entry must be defined");
                    }
                }
                "root_path_env" => {
                    let lit = input.parse::<LitStr>()?;
                    if root_path_env.is_some() {
                        bail!(lit, "field `root_path_env` is already defined");
                    }
                    root_path_env = Some(lit);
                }
                "src" | "path" | "define" | "include" | "vulkan_version" | "spirv_version" => {
                    bail!(
                        field_ident,
                        "this copy of the crate has no compiler: `cargo xtask shaders` makes the \
                    SPIR-V, and `bytes` reads it",
                    )
                }
                "generate_structs" => {
                    let lit = input.parse::<LitBool>()?;
                    if generate_structs.is_some() {
                        bail!(lit, "field `generate_structs` is already defined");
                    }
                    generate_structs = Some(lit.value);
                }
                "custom_derives" => {
                    let in_brackets;
                    bracketed!(in_brackets in input);

                    while !in_brackets.is_empty() {
                        if custom_derives.is_none() {
                            custom_derives = Some(Vec::new());
                        }

                        custom_derives
                            .as_mut()
                            .unwrap()
                            .push(in_brackets.parse::<SynPath>()?);

                        if !in_brackets.is_empty() {
                            in_brackets.parse::<Token![,]>()?;
                        }
                    }
                }
                "types_meta" => {
                    bail!(
                        field_ident,
                        "you no longer need to add any derives to use the generated structs in \
                        buffers, and you also no longer need bytemuck as a dependency, because \
                        `BufferContents` is derived automatically for the generated structs; if \
                        you need to add additional derives (e.g. `Debug`, `PartialEq`) then please \
                        use the `custom_derives` field of the macro",
                    );
                }
                "linalg_type" => {
                    let lit = input.parse::<LitStr>()?;
                    if linalg_type.is_some() {
                        bail!(lit, "field `linalg_type` is already defined");
                    }

                    linalg_type = Some(match lit.value().as_str() {
                        "std" => LinAlgType::Std,
                        "cgmath" => LinAlgType::CgMath,
                        "nalgebra" => LinAlgType::Nalgebra,
                        ty => bail!(lit, "expected `std`, `cgmath` or `nalgebra`, found `{ty}`"),
                    });
                }
                "dump" => {
                    let lit = input.parse::<LitBool>()?;
                    if dump.is_some() {
                        bail!(lit, "field `dump` is already defined");
                    }

                    dump = Some(lit);
                }
                field => bail!(
                    field_ident,
                    "expected `bytes`, `shaders`, `root_path_env`, `generate_structs`, \
                    `custom_derives`, `linalg_type` or `dump` as a field, found `{field}`",
                ),
            }

            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        if shaders.is_empty() {
            bail!("please specify the `bytes` of at least one shader");
        }

        Ok(MacroInput {
            root_path_env,
            shaders: shaders
                .into_iter()
                .filter_map(|(name, path)| Some((name, path?)))
                .collect(),
            generate_structs: generate_structs.unwrap_or(true),
            custom_derives: custom_derives.unwrap_or_else(|| {
                vec![
                    parse_quote! { ::std::clone::Clone },
                    parse_quote! { ::std::marker::Copy },
                ]
            }),
            linalg_type: linalg_type.unwrap_or_default(),
            dump: dump.unwrap_or_else(|| LitBool::new(false, Span::call_site())),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LinAlgType {
    #[default]
    Std,
    CgMath,
    Nalgebra,
}

macro_rules! bail {
    ($msg:literal $(,)?) => {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!($msg),
        ))
    };
    ($span:expr, $msg:literal $(,)?) => {
        return Err(syn::Error::new_spanned(&$span, format!($msg)))
    };
}
use bail;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_shader_has_one_stage() {
        let refused = |fields: &str| {
            let input = format!("shaders: {{ first: {{ {fields} }} }}");
            let input = syn::parse_str::<MacroInput>(&input);
            input.err().map(|e| e.to_string()).unwrap_or_default()
        };
        assert_eq!(refused(r#"ty: "compute", bytes: "a""#), "");
        assert!(refused(r#"bytes: "a""#).contains("specify the `ty`"));
        assert!(refused(r#"ty: "pixel", bytes: "a""#).contains("expected one of"));
        let twice = refused(r#"ty: "compute", ty: "compute", bytes: "a""#);
        assert!(twice.contains("already defined"));
    }
}
