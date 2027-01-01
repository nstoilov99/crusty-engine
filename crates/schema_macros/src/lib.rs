//! `#[derive(Schema)]`: the description of a struct or an enum, and the way
//! between it and a `schema::Value`. Doc comments become the help texts.
//!
//! On the type:
//!
//! | `#[schema(…)]` | Meaning |
//! |---|---|
//! | `key = "Name"` | how files name it, if not as Rust does |
//! | `group = "Physics"` | where the editor lists it |
//! | `gone("a", "b")` | keys of older files that mean nothing now |
//! | `upgrade = path` | a `fn(&mut Node)` that turns another old form into this one |
//! | `fits = path` | a `fn(&Self) -> bool`: one that does not is kept as the file has it |
//! | `tag = "shape"` | of an enum: the key under which files have the case (`type`) |
//! | `braces` | of an enum: files have its cases in curly brackets |
//!
//! On the case of an enum: `key`, and `default` for the one that a new value has if
//! there is no `#[default]`. Without both it is the first.
//!
//! On a field, also on one of an enum's case:
//!
//! | `#[schema(…)]` | Meaning |
//! |---|---|
//! | `key = "name"` | as above. The one field of `Drag(f32)` is called `value` |
//! | `was("old")` | keys that it had before |
//! | `missing = 0.0` | what a file means that leaves it out, if not the default |
//! | `default = 1.0` | of a case's field only: what it is in a new one |
//! | `needed` | of a case: without a value here that fits, the whole one does not fit |
//! | `omit` | not written while it is what leaving it out means |
//! | `transient` | runtime state that scripts may read, of a type that is `Data`: described, and in no value and no file |
//! | `skip` | a handle or a cache of the engine: not described at all |
//! | `color`, `degrees`, `radians` | what the numbers are |
//! | `asset = "mesh"` | a text is the path of such a file |
//! | `entity`, `entity = "Door"` | a text is the id of an entity, with this component |
//! | `unit = "m/s"`, `range(0.0..=1.0)`, `group = "Shadow"` | for the editor |
//! | `at_most = "max_speed"` | another number of the same type, which an edit keeps at or above this one |
//! | `label = "Day Length"` | what the editor calls it, if the key does not say it |
//! | `flags("a")` | any other mark. The editor knows `hidden`, without a row, `srgb`, for a colour that is stored that way, and `help_below`, for a field whose last sentence of help stands below it. A text with `input_context` is the name of one of the project's mapping contexts, and one with `input_action` that of an action; with `Digital`, `Axis1D`, `Axis2D` or `Axis3D` beside it, those with such a value come first |
//!
//! An edit of a component leaves its `transient` and `skip` fields alone. Those of a struct
//! or a list in it start anew, so runtime state belongs to the component itself.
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
    group: String,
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
    needed: bool,
    /// Turns the kind of the Rust type into the one that is meant.
    kind: Option<TokenStream>,
    unit: String,
    range: Option<ExprRange>,
    at_most: Option<String>,
    label: String,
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
    /// The type of the field that is never below it.
    above: Option<&'a syn::Type>,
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
) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("schema")) {
        attr.parse_nested_meta(|meta| {
            let name = meta
                .path
                .get_ident()
                .map(ToString::to_string)
                .unwrap_or_default();
            if found.contains(&name) {
                return Err(meta.error("this mark is there twice"));
            }
            if !read(&name, &meta)? {
                return Err(meta.error("this mark is unknown here"));
            }
            found.push(name);
            Ok(())
        })?;
    }
    Ok(found)
}

fn type_marks(attrs: &[Attribute], is_enum: bool) -> Result<TypeMarks> {
    let mut marks = TypeMarks::default();
    each_mark(attrs, |name, meta| {
        match name {
            "key" => marks.key = Some(text(meta)?),
            "group" => marks.group = text(meta)?,
            "gone" => marks.gone = texts(meta)?,
            "upgrade" => marks.upgrade = Some(meta.value()?.parse()?),
            "fits" => marks.fits = Some(meta.value()?.parse()?),
            "tag" if is_enum => {
                marks.tag = Some(text(meta)?).filter(|tag| !tag.is_empty());
                if marks.tag.is_none() {
                    return Err(meta.error("a tag has a name"));
                }
            }
            "braces" if is_enum => marks.braces = true,
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    Ok(marks)
}

fn field_marks(attrs: &[Attribute], in_case: bool) -> Result<FieldMarks> {
    let mut marks = FieldMarks::default();
    let found = each_mark(attrs, |name, meta| {
        match name {
            "key" => marks.key = Some(text(meta)?),
            "was" => marks.was = texts(meta)?,
            "missing" => marks.missing = Some(meta.value()?.parse()?),
            "default" if in_case => marks.default = Some(meta.value()?.parse()?),
            "omit" => marks.omit = true,
            "transient" if !in_case => marks.transient = true,
            "skip" if !in_case => marks.skip = true,
            "needed" if in_case => marks.needed = true,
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
                let range: ExprRange = content.parse()?;
                if let (syn::RangeLimits::HalfOpen(dots), Some(_)) = (&range.limits, &range.end) {
                    return Err(Error::new(dots.span(), "the end is part of it: `..=`"));
                }
                marks.range = Some(range);
            }
            "at_most" => marks.at_most = Some(text(meta)?),
            "label" => marks.label = text(meta)?,
            "group" => marks.group = text(meta)?,
            "flags" => marks.flags = texts(meta)?,
            _ => return Ok(false),
        }
        Ok(true)
    })?;
    let has = |name: &&str| found.iter().any(|found| found == name);
    let kinds = ["color", "degrees", "radians", "asset", "entity"];
    let of_files = ["was", "missing", "omit"];
    let wrong = if marks.skip && found.len() > 1 {
        "a field that is skipped has no other marks"
    } else if marks.transient && of_files.iter().any(has) {
        "no file has a field that is transient"
    } else if kinds.iter().filter(|kind| has(kind)).count() > 1 {
        "a field is of one kind"
    } else if marks.needed && ["omit", "missing"].iter().any(has) {
        "a field that is needed is never left out"
    } else {
        return Ok(marks);
    };
    Err(Error::new(attrs[0].span(), wrong))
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

/// The fields that are described, and those that no value has. One can be both.
fn described<'a>(fields: &'a Fields, in_case: bool) -> Result<(Vec<Field<'a>>, Vec<syn::Ident>)> {
    let mut described = Vec::new();
    let mut state = Vec::new();
    for field in fields {
        let marks = field_marks(&field.attrs, in_case)?;
        let ident = match (&field.ident, fields.len()) {
            (Some(ident), _) => ident.clone(),
            (None, 1) if in_case => quote::format_ident!("value", span = field.span()),
            (None, _) => return Err(Error::new(field.span(), "a field needs a name")),
        };
        if marks.skip || marks.transient {
            state.push(ident.clone());
        }
        if marks.skip {
            continue;
        }
        let key = marks.key.clone().unwrap_or_else(|| ident.to_string());
        let help = help(&field.attrs);
        described.push(Field {
            ident,
            ty: &field.ty,
            key,
            help,
            marks,
            above: None,
        });
    }
    for at in 0..described.len() {
        let field: &Field = &described[at];
        let Some(other) = &field.marks.at_most else {
            continue;
        };
        let mut saved = described.iter().filter(|field| !field.marks.transient);
        let Some(above) = saved.find(|it| it.key == *other && it.key != field.key) else {
            let error = format!("files have no other field '{other}'");
            return Err(Error::new(field.ident.span(), error));
        };
        described[at].above = Some(above.ty);
    }
    Ok((described, state))
}

/// That a key leads to one thing. `taken` are those that no field may have.
fn check_keys<'a>(fields: &'a [Field], mut taken: Vec<&'a str>) -> Result<()> {
    let mut described = Vec::new();
    for field in fields {
        let error = |key| {
            let twice = format!("the key '{key}' is there twice");
            Err(Error::new(field.ident.span(), twice))
        };
        if described.contains(&&field.key) {
            return error(&field.key);
        }
        described.push(&field.key);
        // In a file it may be one that means nothing now.
        if field.marks.transient {
            continue;
        }
        for key in std::iter::once(&field.key).chain(&field.marks.was) {
            if taken.contains(&key.as_str()) {
                return error(key);
            }
            taken.push(key);
        }
    }
    Ok(())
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
            above,
        } = self;
        let FieldMarks {
            was,
            unit,
            at_most,
            label,
            group,
            flags,
            needed,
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
        let at_most = match above {
            Some(above) => {
                let numbers = quote_spanned!(ty.span()=> ::schema::__private::both_numbers);
                quote!({
                    #numbers(
                        ::std::marker::PhantomData::<#ty>,
                        ::std::marker::PhantomData::<#above>,
                    );
                    ::std::option::Option::Some(#at_most.into())
                })
            }
            None => quote!(::std::option::Option::None),
        };
        let rust = ident.to_string();
        quote!(::schema::Field {
            key: #key.into(),
            was: ::std::vec![#(#was.into()),*],
            rust: #rust.into(),
            rust_type: ::std::any::type_name::<#ty>().into(),
            type_id: ::std::option::Option::Some(::std::any::TypeId::of::<#ty>()),
            help: #help.into(),
            kind: #kind,
            default: #default,
            missing: #missing,
            unit: #unit.into(),
            range: ::schema::Range { min: #min, max: #max },
            at_most: #at_most,
            label: #label.into(),
            group: #group.into(),
            needed: #needed,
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
        match marks.needed {
            true => quote!(::schema::__private::take_needed::<#ty>(fields, #key, kept)?),
            false => quote!(::schema::__private::take::<#ty>(fields, #key, kept, || #missing)),
        }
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
        Data::Struct(data) => of_struct(ident, &data.fields, &marks)?,
        Data::Enum(data) => of_enum(data, &marks)?,
        Data::Union(_) => return Err(Error::new(ident.span(), "Schema is not for unions")),
    };
    let Parts {
        shape,
        to_value,
        from_value,
        offsets,
        state,
        live,
    } = parts;
    let name = ident.to_string();
    let key = marks.key.as_ref().unwrap_or(&name);
    let (gone, group, help) = (&marks.gone, &marks.group, help(&input.attrs));
    let upgrade = match &marks.upgrade {
        Some(upgrade) => quote!(::std::option::Option::Some(#upgrade)),
        None => quote!(::std::option::Option::None),
    };
    let read = match &marks.fits {
        Some(fits) => quote!(::std::option::Option::filter(Self::__read(value, kept), #fits)),
        None => quote!(Self::__read(value, kept)),
    };
    Ok(quote! {
        #[automatically_derived]
        impl ::schema::Data for #ident {
            fn kind() -> ::schema::Kind {
                ::schema::Kind::Type(<Self as ::schema::Schema>::describe().clone())
            }

            fn to_value(&self) -> ::schema::Value {
                #to_value
            }

            fn from_value(
                value: &::schema::Value,
                kept: &mut ::schema::Kept,
            ) -> ::std::option::Option<Self> {
                #read
            }
        }

        impl #ident {
            /// Apart from `from_value`, so that nothing in here hides the function
            /// that `fits` names.
            #[doc(hidden)]
            fn __read(
                value: &::schema::Value,
                kept: &mut ::schema::Kept,
            ) -> ::std::option::Option<Self> {
                #from_value
            }
        }

        // SAFETY: the offsets are those of the described fields, in their order, and
        // `TypeId::of` is asked for the types that these fields have.
        #[automatically_derived]
        unsafe impl ::schema::Schema for #ident {
            fn describe() -> &'static ::std::sync::Arc<::schema::Type> {
                static TYPE: ::std::sync::OnceLock<::std::sync::Arc<::schema::Type>> =
                    ::std::sync::OnceLock::new();
                TYPE.get_or_init(|| {
                    ::std::sync::Arc::new(::schema::Type {
                        key: #key.into(),
                        rust: ::std::concat!(::std::module_path!(), "::", #name).into(),
                        help: #help.into(),
                        group: #group.into(),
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

            fn swap_state(&mut self, other: &mut Self) {
                #(::std::mem::swap(&mut self.#state, &mut other.#state);)*
                let _ = other;
            }

            fn live(&self) -> ::schema::Fields {
                ::std::vec![#(#live),*]
            }
        }
    })
}

/// What differs between a struct and an enum.
struct Parts {
    shape: TokenStream,
    to_value: TokenStream,
    from_value: TokenStream,
    offsets: Vec<TokenStream>,
    /// The fields that no value has.
    state: Vec<syn::Ident>,
    /// The described ones of them, with what they have.
    live: Vec<TokenStream>,
}

fn of_struct(ident: &syn::Ident, fields: &Fields, marks: &TypeMarks) -> Result<Parts> {
    let (described, state) = described(fields, false)?;
    check_keys(&described, marks.gone.iter().map(String::as_str).collect())?;
    let saved: Vec<_> = described
        .iter()
        .filter(|field| !field.marks.transient)
        .collect();
    let new = |field: &Field| {
        let ident = &field.ident;
        quote!(<Self as ::std::default::Default>::default().#ident)
    };
    let descriptions = described.iter().map(|field| {
        let ident = &field.ident;
        field.describe(quote!(a_new_one.#ident))
    });
    let values = saved.iter().map(|field| {
        let ident = &field.ident;
        field.to_value(quote!(&self.#ident))
    });
    let live = described.iter().filter(|field| field.marks.transient);
    let live = live.map(|field| {
        let ident = &field.ident;
        field.to_value(quote!(&self.#ident))
    });
    let live = live.collect();
    let read = saved.iter().map(|field| {
        let (ident, take) = (&field.ident, field.take(new(field)));
        quote!(#ident: #take)
    });
    let keys = saved.iter().map(|field| &field.key);
    let rest = (!state.is_empty()).then(|| quote!(..<Self as ::std::default::Default>::default()));
    Ok(Parts {
        shape: quote!({
            let a_new_one = <Self as ::std::default::Default>::default();
            ::schema::Shape::Struct(::std::vec![#(#descriptions),*])
        }),
        to_value: quote!(::schema::Value::Struct(::std::vec![#(#values),*])),
        from_value: quote! {
            let ::schema::Value::Struct(fields) = value else {
                return ::std::option::Option::None;
            };
            let read = Self { #(#read,)* #rest };
            ::schema::__private::keep_unknown(fields, &[#(#keys),*], kept);
            ::std::option::Option::Some(read)
        },
        offsets: described
            .iter()
            .map(|Field { ident: field, .. }| quote!(::std::mem::offset_of!(#ident, #field)))
            .collect(),
        state,
        live,
    })
}

fn of_enum(data: &syn::DataEnum, marks: &TypeMarks) -> Result<Parts> {
    let mut descriptions = Vec::new();
    let mut to_values = Vec::new();
    let mut reads = Vec::new();
    let mut keys = Vec::new();
    let mut default = None;
    let tag = marks.tag.as_deref().unwrap_or("type");
    for (place, case) in data.variants.iter().enumerate() {
        let mut attrs = case.attrs.iter();
        let mut is_default = attrs.any(|attr| attr.path().is_ident("default"));
        let ident = &case.ident;
        let name = ident.to_string();
        let mut key = name.clone();
        each_mark(&case.attrs, |mark, meta| {
            match mark {
                "key" => key = text(meta)?,
                "default" => is_default = true,
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        if keys.contains(&key) {
            return Err(Error::new(ident.span(), "another case has this key too"));
        }
        if is_default && default.replace(place).is_some() {
            return Err(Error::new(ident.span(), "another case is the default too"));
        }
        keys.push(key.clone());
        let (fields, _) = described(&case.fields, true)?;
        let taken = marks.gone.iter().map(String::as_str).chain([tag]);
        check_keys(&fields, taken.collect())?;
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
            ::schema::__private::keep_unknown(fields, &[#(#keys),*], kept);
            read
        }));
    }
    let (braces, default) = (marks.braces, default.unwrap_or(0));
    Ok(Parts {
        shape: quote!(::schema::Shape::Choice(::schema::Choice {
            tag: #tag.into(),
            braces: #braces,
            cases: ::std::vec![#(#descriptions),*],
            default: #default,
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
        state: Vec::new(),
        live: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(code: &str) -> Option<String> {
        let input = syn::parse_str(code).expect("Rust code");
        expand(&input).err().map(|error| error.to_string())
    }

    /// Each of these would lose data of a file, or do nothing.
    #[test]
    fn what_makes_no_sense_is_refused() {
        let right = [
            r#"struct S { #[schema(was("c"), range(0..=10))] a: i32, b: i32 }"#,
            r#"#[schema(tag = "kind")] enum E { A { ty: String }, #[schema(key = "C", default)] B }"#,
            "enum E { #[default] #[schema(default)] A, B }",
            // It was in files, and is not any more.
            r#"#[schema(gone("a"))] struct S { #[schema(transient)] a: i32 }"#,
        ];
        for code in right {
            assert_eq!(error(code), None, "{code}");
        }
        let wrong = [
            (
                r#"struct S { #[schema(was("b"))] a: i32, b: i32 }"#,
                "the key 'b' is there twice",
            ),
            (
                r#"struct S { #[schema(key = "b")] a: i32, b: i32 }"#,
                "the key 'b' is there twice",
            ),
            (
                r#"#[schema(gone("a"))] struct S { a: i32 }"#,
                "the key 'a' is there twice",
            ),
            (
                r#"#[schema(tag = "kind")] enum E { A { kind: String } }"#,
                "the key 'kind' is there twice",
            ),
            (
                r#"enum E { #[schema(key = "B")] A, B }"#,
                "another case has this key too",
            ),
            (
                r#"struct S { #[schema(was("b"), was("c"))] a: i32 }"#,
                "this mark is there twice",
            ),
            (
                "struct S { #[schema(degrees, radians)] a: f32 }",
                "a field is of one kind",
            ),
            (
                "struct S { #[schema(skip, omit)] a: i32 }",
                "a field that is skipped has no other marks",
            ),
            (
                r#"struct S { #[schema(transient, was("b"))] a: i32 }"#,
                "no file has a field that is transient",
            ),
            (
                "enum E { A { #[schema(needed, omit)] a: i32 } }",
                "a field that is needed is never left out",
            ),
            (
                "enum E { #[default] A, #[schema(default)] B }",
                "another case is the default too",
            ),
            (
                "struct S { #[schema(range(0..10))] a: i32 }",
                "the end is part of it: `..=`",
            ),
            (
                r#"#[schema(tag = "")] enum E { A { a: i32 } }"#,
                "a tag has a name",
            ),
            (
                "struct S { #[schema(colour)] a: i32 }",
                "this mark is unknown here",
            ),
            (
                r#"struct S { #[schema(at_most = "b")] a: i32 }"#,
                "files have no other field 'b'",
            ),
            (
                r#"struct S { #[schema(at_most = "a")] a: i32 }"#,
                "files have no other field 'a'",
            ),
            (
                r#"struct S { #[schema(at_most = "b")] a: i32, #[schema(transient)] b: i32 }"#,
                "files have no other field 'b'",
            ),
        ];
        for (code, message) in wrong {
            assert_eq!(error(code).as_deref(), Some(message), "{code}");
        }
    }
}
