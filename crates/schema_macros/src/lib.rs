//! `#[derive(Schema)]`: the description of a struct or an enum, and the way
//! between it and a `schema::Value`. Doc comments become the help texts.
//!
//! On the type:
//!
//! | `#[schema(…)]` | Meaning |
//! |---|---|
//! | `key = "Name"` | how files name it, if not as Rust does |
//! | `gone("a", "b")` | keys of older files that mean nothing now |
//! | `upgrade = path` | a `fn(&mut Node)` that turns another old form into this one |
//! | `fits = path` | a `fn(&Self) -> bool`: one that does not is kept as the file has it |
//! | `tag = "shape"` | of an enum: the key under which files have the case (`type`) |
//! | `braces` | of an enum: files have its cases in curly brackets |
//!
//! On a field, also on one of an enum's case:
//!
//! | `#[schema(…)]` | Meaning |
//! |---|---|
//! | `key = "name"` | as above. The one field of `Drag(f32)` is called `value` |
//! | `was("old")` | keys that it had before |
//! | `missing = 0.0` | what a file means that leaves it out, if not the default |
//! | `default = 1.0` | of a case's field only: what it is in a new one |
//! | `omit` | not written while it is what leaving it out means |
//! | `transient` | runtime state: described, and in no value and no file |
//! | `skip` | not described at all |
//! | `color`, `degrees`, `radians` | what the numbers are |
//! | `asset = "mesh"` | a text is the path of such a file |
//! | `entity`, `entity = "Door"` | a text is the id of an entity, with this component |
//! | `unit = "m/s"`, `range(0.0..=1.0)`, `group = "Shadow"` | for the editor |
//! | `flags("a")` | any other mark |
//!
//! A struct needs `Default`: that is what a new one holds. A type cannot contain
//! itself, not even in a list.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::meta::ParseNestedMeta;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Error, Expr, ExprRange, Fields, LitStr, Result, Token};

#[proc_macro_derive(Schema, attributes(schema))]
pub fn derive_schema(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);
    expand(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

#[derive(Default)]
struct TypeMarks {
    key: Option<String>,
    gone: Vec<String>,
    upgrade: Option<Expr>,
    fits: Option<Expr>,
    tag: Option<String>,
    braces: bool,
}

#[derive(Default)]
struct FieldMarks {
    key: Option<String>,
    was: Vec<String>,
    missing: Option<Expr>,
    default: Option<Expr>,
    omit: bool,
    transient: bool,
    skip: bool,
    /// Turns the kind of the Rust type into the one that is meant.
    kind: Option<TokenStream>,
    unit: String,
    range: Option<ExprRange>,
    group: String,
    flags: Vec<String>,
}

/// A field that is described.
struct Field<'a> {
    /// Its name, or what the pattern of a case calls it.
    ident: syn::Ident,
    ty: &'a syn::Type,
    key: String,
    help: String,
    marks: FieldMarks,
}

fn text(meta: &ParseNestedMeta) -> Result<String> {
    Ok(meta.value()?.parse::<LitStr>()?.value())
}

fn texts(meta: &ParseNestedMeta) -> Result<Vec<String>> {
    let content;
    syn::parenthesized!(content in meta.input);
    let texts = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
    Ok(texts.iter().map(LitStr::value).collect())
}

fn each_mark(
    attrs: &[Attribute],
    mut read: impl FnMut(&str, &ParseNestedMeta) -> Result<bool>,
) -> Result<()> {
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("schema")) {
        attr.parse_nested_meta(|meta| {
            let name = meta
                .path
                .get_ident()
                .map(ToString::to_string)
                .unwrap_or_default();
            match read(&name, &meta)? {
                true => Ok(()),
                false => Err(meta.error("this mark is unknown here")),
            }
        })?;
    }
    Ok(())
}

fn type_marks(attrs: &[Attribute], is_enum: bool) -> Result<TypeMarks> {
    let mut marks = TypeMarks::default();
    each_mark(attrs, |name, meta| {
        match name {
            "key" => marks.key = Some(text(meta)?),
            "gone" => marks.gone = texts(meta)?,
            "upgrade" => marks.upgrade = Some(meta.value()?.parse()?),
            "fits" => marks.fits = Some(meta.value()?.parse()?),
            "tag" if is_enum => marks.tag = Some(text(meta)?),
            "braces" if is_enum => marks.braces = true,
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    Ok(marks)
}

fn field_marks(attrs: &[Attribute], in_case: bool) -> Result<FieldMarks> {
    let mut marks = FieldMarks::default();
    each_mark(attrs, |name, meta| {
        match name {
            "key" => marks.key = Some(text(meta)?),
            "was" => marks.was = texts(meta)?,
            "missing" => marks.missing = Some(meta.value()?.parse()?),
            "default" if in_case => marks.default = Some(meta.value()?.parse()?),
            "omit" => marks.omit = true,
            "transient" if !in_case => marks.transient = true,
            "skip" if !in_case => marks.skip = true,
            "color" => marks.kind = Some(quote!(::schema::Kind::into_color)),
            "degrees" => marks.kind = Some(quote!(::schema::Kind::into_degrees)),
            "radians" => marks.kind = Some(quote!(::schema::Kind::into_radians)),
            "asset" => {
                let kind = text(meta)?;
                marks.kind = Some(quote!((|kind| ::schema::Kind::into_asset(kind, #kind))));
            }
            "entity" if meta.input.peek(Token![=]) => {
                let with = text(meta)?;
                let with = quote!(::std::option::Option::Some(#with));
                marks.kind = Some(quote!((|kind| ::schema::Kind::into_entity(kind, #with))));
            }
            "entity" => {
                let with = quote!(::std::option::Option::None);
                marks.kind = Some(quote!((|kind| ::schema::Kind::into_entity(kind, #with))));
            }
            "unit" => marks.unit = text(meta)?,
            "range" => {
                let content;
                syn::parenthesized!(content in meta.input);
                marks.range = Some(content.parse()?);
            }
            "group" => marks.group = text(meta)?,
            "flags" => marks.flags = texts(meta)?,
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    Ok(marks)
}

/// The doc comment: one line for each paragraph.
fn help(attrs: &[Attribute]) -> String {
    let mut help = String::new();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("doc")) {
        let syn::Meta::NameValue(doc) = &attr.meta else {
            continue;
        };
        let Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(line),
            ..
        }) = &doc.value
        else {
            continue;
        };
        match line.value().trim() {
            "" => help.push('\n'),
            line => {
                if !help.is_empty() && !help.ends_with('\n') {
                    help.push(' ');
                }
                help.push_str(line);
            }
        }
    }
    help.trim().to_string()
}

/// The fields that are described, and whether there are others.
fn described<'a>(fields: &'a Fields, in_case: bool) -> Result<(Vec<Field<'a>>, bool)> {
    let mut described = Vec::new();
    let mut others = false;
    for field in fields {
        let marks = field_marks(&field.attrs, in_case)?;
        let ident = match (&field.ident, fields.len()) {
            (Some(ident), _) => ident.clone(),
            (None, 1) if in_case => quote::format_ident!("value", span = field.span()),
            (None, _) => return Err(Error::new(field.span(), "a field needs a name")),
        };
        others |= marks.skip || marks.transient;
        if marks.skip {
            continue;
        }
        let key = marks.key.clone().unwrap_or_else(|| ident.to_string());
        if let Some(twice) = described.iter().find(|other: &&Field| other.key == key) {
            return Err(Error::new(
                twice.ident.span(),
                "another field has this key too",
            ));
        }
        let help = help(&field.attrs);
        described.push(Field {
            ident,
            ty: &field.ty,
            key,
            help,
            marks,
        });
    }
    Ok((described, others))
}

impl Field<'_> {
    /// `new` is what a new one has.
    fn describe(&self, new: TokenStream) -> TokenStream {
        let Self {
            ident,
            ty,
            key,
            help,
            marks,
        } = self;
        let FieldMarks {
            was,
            unit,
            group,
            flags,
            omit,
            transient,
            ..
        } = marks;
        let mut kind = quote_spanned!(ty.span()=> <#ty as ::schema::Data>::kind());
        if let Some(turn) = &marks.kind {
            kind = quote!(#turn(#kind));
        }
        let value = |rust: &TokenStream| quote!(<#ty as ::schema::Data>::to_value(&#rust));
        let default = value(&new);
        let missing = match &marks.missing {
            Some(missing) => {
                let missing = value(&quote!({ let missing: #ty = #missing; missing }));
                quote!(::std::option::Option::Some(#missing))
            }
            None => quote!(::std::option::Option::None),
        };
        let end = |end: Option<&Expr>| match end {
            Some(end) => quote!(::std::option::Option::Some((#end) as f64)),
            None => quote!(::std::option::Option::None),
        };
        let min = end(marks
            .range
            .as_ref()
            .and_then(|range| range.start.as_deref()));
        let max = end(marks.range.as_ref().and_then(|range| range.end.as_deref()));
        let rust = ident.to_string();
        quote!(::schema::Field {
            key: #key.into(),
            was: ::std::vec![#(#was.into()),*],
            rust: #rust.into(),
            rust_type: ::std::any::type_name::<#ty>().into(),
            help: #help.into(),
            kind: #kind,
            default: #default,
            missing: #missing,
            unit: #unit.into(),
            range: ::schema::Range { min: #min, max: #max },
            group: #group.into(),
            omit: #omit,
            transient: #transient,
            flags: ::std::vec![#(#flags.into()),*],
        })
    }

    /// Reads it from `fields`. `new` is what a new one has.
    fn take(&self, new: TokenStream) -> TokenStream {
        let Self { ty, key, marks, .. } = self;
        let missing = marks
            .missing
            .as_ref()
            .map_or(new, |missing| quote!(#missing));
        quote!(::schema::take::<#ty>(fields, #key, kept, || #missing))
    }

    /// Of a case.
    fn new_in_case(&self) -> TokenStream {
        match &self.marks.default {
            Some(default) => quote!(#default),
            None => quote!(::std::default::Default::default()),
        }
    }

    fn to_value(&self, rust: TokenStream) -> TokenStream {
        let key = &self.key;
        quote!((::schema::Name::Borrowed(#key), ::schema::Data::to_value(#rust)))
    }
}

fn expand(input: &DeriveInput) -> Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.generics.span(),
            "Schema is not for generic types",
        ));
    }
    let ident = &input.ident;
    let marks = type_marks(&input.attrs, matches!(input.data, Data::Enum(_)))?;
    let parts = match &input.data {
        Data::Struct(data) => of_struct(ident, &data.fields)?,
        Data::Enum(data) => of_enum(data, &marks)?,
        Data::Union(_) => return Err(Error::new(ident.span(), "Schema is not for unions")),
    };
    let Parts {
        kind,
        shape,
        to_value,
        from_value,
        offsets,
    } = parts;
    let name = ident.to_string();
    let key = marks.key.as_ref().unwrap_or(&name);
    let (gone, help) = (&marks.gone, help(&input.attrs));
    let upgrade = match &marks.upgrade {
        Some(upgrade) => quote!(::std::option::Option::Some(#upgrade)),
        None => quote!(::std::option::Option::None),
    };
    let fits = marks
        .fits
        .iter()
        .map(|fits| quote!(let read = read.filter(#fits);));
    Ok(quote! {
        #[automatically_derived]
        impl ::schema::Data for #ident {
            fn kind() -> ::schema::Kind {
                ::schema::Kind::#kind(<Self as ::schema::Schema>::describe().clone())
            }

            fn to_value(&self) -> ::schema::Value {
                #to_value
            }

            fn from_value(
                value: &::schema::Value,
                kept: &mut ::schema::Kept,
            ) -> ::std::option::Option<Self> {
                let read: ::std::option::Option<Self> = { #from_value };
                #(#fits)*
                read
            }
        }

        #[automatically_derived]
        impl ::schema::Schema for #ident {
            fn describe() -> &'static ::std::sync::Arc<::schema::Type> {
                static TYPE: ::std::sync::OnceLock<::std::sync::Arc<::schema::Type>> =
                    ::std::sync::OnceLock::new();
                TYPE.get_or_init(|| {
                    ::std::sync::Arc::new(::schema::Type {
                        key: #key.into(),
                        rust: ::std::concat!(::std::module_path!(), "::", #name).into(),
                        help: #help.into(),
                        shape: #shape,
                        gone: ::std::vec![#(#gone.into()),*],
                        upgrade: #upgrade,
                        flags: ::std::vec![],
                    })
                })
            }

            fn offsets() -> &'static [usize] {
                &[#(#offsets),*]
            }
        }
    })
}

/// What differs between a struct and an enum.
struct Parts {
    kind: TokenStream,
    shape: TokenStream,
    to_value: TokenStream,
    from_value: TokenStream,
    offsets: Vec<TokenStream>,
}

fn of_struct(ident: &syn::Ident, fields: &Fields) -> Result<Parts> {
    let (described, others) = described(fields, false)?;
    let saved: Vec<_> = described
        .iter()
        .filter(|field| !field.marks.transient)
        .collect();
    let new = |field: &Field| {
        let ident = &field.ident;
        quote!(<Self as ::std::default::Default>::default().#ident)
    };
    let descriptions = described.iter().map(|field| field.describe(new(field)));
    let values = saved.iter().map(|field| {
        let ident = &field.ident;
        field.to_value(quote!(&self.#ident))
    });
    let read = saved.iter().map(|field| {
        let (ident, take) = (&field.ident, field.take(new(field)));
        quote!(#ident: #take)
    });
    let keys = saved.iter().map(|field| &field.key);
    let rest = others.then(|| quote!(..<Self as ::std::default::Default>::default()));
    Ok(Parts {
        kind: quote!(Struct),
        shape: quote!(::schema::Shape::Struct(::std::vec![#(#descriptions),*])),
        to_value: quote!(::schema::Value::Struct(::std::vec![#(#values),*])),
        from_value: quote! {
            let ::schema::Value::Struct(fields) = value else {
                return ::std::option::Option::None;
            };
            let read = Self { #(#read,)* #rest };
            ::schema::keep_unknown(fields, &[#(#keys),*], kept);
            ::std::option::Option::Some(read)
        },
        offsets: described
            .iter()
            .map(|Field { ident: field, .. }| quote!(::std::mem::offset_of!(#ident, #field)))
            .collect(),
    })
}

fn of_enum(data: &syn::DataEnum, marks: &TypeMarks) -> Result<Parts> {
    let mut descriptions = Vec::new();
    let mut to_values = Vec::new();
    let mut reads = Vec::new();
    for case in &data.variants {
        let ident = &case.ident;
        let name = ident.to_string();
        let mut key = name.clone();
        each_mark(&case.attrs, |mark, meta| {
            if mark == "key" {
                key = text(meta)?;
            }
            Ok(mark == "key")
        })?;
        let (fields, _) = described(&case.fields, true)?;
        let help = help(&case.attrs);
        let described = fields.iter().map(|field| {
            let (ty, new) = (field.ty, field.new_in_case());
            field.describe(quote!({ let new: #ty = #new; new }))
        });
        descriptions.push(quote!(::schema::Case {
            key: #key.into(),
            rust: #name.into(),
            help: #help.into(),
            fields: ::std::vec![#(#described),*],
        }));

        let names: Vec<_> = fields.iter().map(|field| &field.ident).collect();
        let pattern = |inside: Vec<TokenStream>| match &case.fields {
            Fields::Named(_) => quote!(Self::#ident { #(#inside),* }),
            Fields::Unnamed(_) => quote!(Self::#ident(#(#inside),*)),
            Fields::Unit => quote!(Self::#ident),
        };
        let bound = pattern(names.iter().map(|name| quote!(#name)).collect());
        let values = fields.iter().map(|field| {
            let ident = &field.ident;
            field.to_value(quote!(#ident))
        });
        to_values.push(quote!(#bound => ::schema::Value::Choice(
            ::schema::Name::Borrowed(#key),
            ::std::vec![#(#values),*],
        )));

        let read = pattern(
            fields
                .iter()
                .map(|field| {
                    let take = field.take(field.new_in_case());
                    match &case.fields {
                        Fields::Named(_) => {
                            let ident = &field.ident;
                            quote!(#ident: #take)
                        }
                        _ => take,
                    }
                })
                .collect(),
        );
        let keys = fields.iter().map(|field| &field.key);
        reads.push(quote!(#key => {
            let read = #read;
            ::schema::keep_unknown(fields, &[#(#keys),*], kept);
            read
        }));
    }
    let tag = marks.tag.as_deref().unwrap_or("type");
    let braces = marks.braces;
    Ok(Parts {
        kind: quote!(Choice),
        shape: quote!(::schema::Shape::Choice(::schema::Choice {
            tag: #tag.into(),
            braces: #braces,
            cases: ::std::vec![#(#descriptions),*],
        })),
        to_value: quote!(match self { #(#to_values),* }),
        from_value: quote! {
            let ::schema::Value::Choice(case, fields) = value else {
                return ::std::option::Option::None;
            };
            kept.below(::schema::Step::Case(case.clone()), |kept| {
                ::std::option::Option::Some(match &**case {
                    #(#reads,)*
                    _ => return ::std::option::Option::None,
                })
            })
        },
        offsets: Vec::new(),
    })
}
