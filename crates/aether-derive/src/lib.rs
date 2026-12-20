//! `#[derive(BlockParams)]`: declare an Aether block's params on its
//! struct fields. And `#[block]`: map a block's channels to its
//! functions (see [`macro@block`]).
//!
//! Each field marked `#[param(...)]` becomes one param. Its type comes
//! from the field's Rust type (any `aether::variable::ValueType`: `f32`,
//! `i32`, `usize`, `bool`, `String`, `PathBuf`, `Vec<f32>`, `Vec<i32>`),
//! and its docs from the field's `///` comments. The derive implements
//! `aether::catalog::BlockParams`, which:
//!
//! - lists the params as `ParamDescriptor`s, for a catalog entry
//!   (`BlockDescriptor::with_params`) or `Flowgraph::add_tunable`;
//! - reads them all from a `BuildContext` (`read_params`);
//! - reports their values (`param_value`);
//! - applies live changes, converted to the field's type and checked
//!   against the param's limits (`apply_param`), which the block's
//!   `Block::set_param` forwards to.
//!
//! ```ignore
//! use aether::catalog::BlockParams;
//! use aether_derive::BlockParams;
//!
//! #[derive(BlockParams)]
//! struct Clip {
//!     name: String,
//!     /// The largest magnitude passed through.
//!     #[param(live, value = 1.0, at_least = 0.0)]
//!     limit: f32,
//!     // ports and other state need no attribute
//! }
//! ```
//!
//! The attributes match the fields of a spec variable, so a param reads
//! like the variable it could have been:
//!
//! ```json
//! { "id": "limit", "type": "f32", "value": "1.0", "live": true, "at_least": 0.0 }
//! ```
//!
//! | Attribute | Spec variable field | Means |
//! |-----------|---------------------|-------|
//! | `id = "text"` | `"id"` | The param's name, if not the field's. |
//! | `type = "path"` | `"type"` | The param's type, if not the field's own (a `String` field can be a `path`). |
//! | `value = 1.0` | `"value"` | The param is optional, with this default. Without it the param is required. |
//! | `live` | `"live": true` | The param can change while the block runs, by code and by blocks in the flowgraph. |
//! | `writers = ["external"]` | `"writers"` | Exactly who may change it while it runs: `external` (code), `graph` (setter blocks), `owner` (the block itself). Implies `live`. |
//! | `doc = "text"` | `"doc"` | The param's docs, if not the field's `///` comments. |
//! | `at_least = n`, `at_most = n` | `"at_least"`, `"at_most"` | Limits on a number, or on every number in a list. |
//! | `one_of = ["a", "b"]` | `"one_of"` | The allowed strings. |
//!
//! Three more have no spec counterpart, because they only make sense for
//! a block's param:
//!
//! | Attribute | Means |
//! |-----------|-------|
//! | `owned` | The block changes it itself: shorthand for `writers = ["owner"]`. |
//! | `suggested = 0.5` | For a required param, the value a front end pre-fills. Defaults to a zero value of the type. |
//! | `on_change = method` | Calls `self.method()` after a live change is applied. |
//!
//! A spec variable's `access` has no counterpart either: a param's value
//! is always the block's own field.
//!
//! Values (`value`, `suggested`) may be written as Rust literals
//! (`1.0`, `-3`, `true`, `"text"`, `[1, 2]`) or as the text a spec would
//! hold (`"1.0"`).

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Expr, ExprArray, Fields, Ident, LitStr, Meta, Type, parse_macro_input,
};

mod handlers;

/// Writes `Block::handlers` and `Block::handle` for an `impl Block`, from
/// `#[on(flow, channel)]` attributes on its functions: one function per
/// channel the block has receiving ports on.
///
/// ```ignore
/// use aether::{Block, ChannelCx, WorkStatus};
///
/// #[aether_derive::block]
/// impl Block for Gate {
///     // name, ports, as_any... as usual.
///
///     // `work` is the `data` channel's function, unless another
///     // function is marked `#[on(direct, ...)]`.
///     fn work(&mut self) -> WorkStatus { /* ... */ }
///
///     #[on(indirect, "commands")]
///     fn on_commands(&mut self, cx: &mut ChannelCx) -> WorkStatus { /* ... */ }
///
///     #[on(indirect, aether::channel::MESSAGES)]
///     fn on_messages(&mut self) { /* ... */ }
/// }
/// ```
///
/// - The flow is `direct` or `indirect`; the channel is any expression
///   giving a `&'static str`.
/// - A function takes `&mut self`, and optionally the `&mut ChannelCx`.
///   It returns a `WorkStatus`, or nothing, which counts as `Idle`.
/// - Marked functions other than `work` and `handle_messages` move to an
///   inherent impl of the type, so they needn't be trait methods.
/// - `work` is added as the `data` function when no function is marked
///   for a direct channel; `handle_messages`, if defined, as the
///   `messages` function when none is marked for an indirect channel.
#[proc_macro_attribute]
pub fn block(attr: TokenStream, item: TokenStream) -> TokenStream {
    if !attr.is_empty() {
        return syn::Error::new(Span::call_site(), "#[block] takes no arguments")
            .into_compile_error()
            .into();
    }
    let item = parse_macro_input!(item as syn::ItemImpl);
    handlers::expand(item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro_derive(BlockParams, attributes(param))]
pub fn derive_block_params(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// One `#[param]` field.
struct Param {
    field: Ident,
    ty: Type,
    id: LitStr,
    /// `type = "..."`, as the `DataType` variant it names.
    data_type: Option<Ident>,
    doc: LitStr,
    /// The writers' `Writer` variants; empty unless live.
    writers: Vec<Ident>,
    value: Option<LitStr>,
    suggested: Option<LitStr>,
    at_least: Option<Expr>,
    at_most: Option<Expr>,
    one_of: Option<ExprArray>,
    on_change: Option<Ident>,
}

/// The `DataType` variant for each type name, as in a spec.
const TYPES: [(&str, &str); 8] = [
    ("i32", "I32"),
    ("f32", "F32"),
    ("usize", "Usize"),
    ("bool", "Bool"),
    ("string", "String"),
    ("path", "Path"),
    ("f32_list", "F32List"),
    ("i32_list", "I32List"),
];

/// The `Writer` variant for each writer name, as in a spec.
const WRITERS: [(&str, &str); 3] = [
    ("external", "External"),
    ("graph", "Graph"),
    ("owner", "Owner"),
];

impl Param {
    /// Whether code or setter blocks may change it, so `apply_param`
    /// must accept it.
    fn settable(&self) -> bool {
        self.writers.iter().any(|w| w != "Owner")
    }

    /// The expression for the param's `DataType`.
    fn data_type(&self) -> TokenStream2 {
        match &self.data_type {
            Some(variant) => quote!(::aether::variable::DataType::#variant),
            None => {
                let ty = &self.ty;
                quote!(<#ty as ::aether::variable::ValueType>::DATA_TYPE)
            }
        }
    }

    /// The expression building this param's `ParamDescriptor`.
    fn descriptor(&self) -> TokenStream2 {
        let Param { id, doc, .. } = self;
        let data_type = self.data_type();
        let mut out = match (&self.value, &self.suggested) {
            (Some(value), _) => quote! {
                ::aether::catalog::ParamDescriptor::optional(#id, #data_type, #value, #doc)
            },
            (None, Some(suggested)) => quote! {
                ::aether::catalog::ParamDescriptor::required(#id, #data_type, #suggested, #doc)
            },
            (None, None) => quote! {
                ::aether::catalog::ParamDescriptor::required(
                    #id,
                    #data_type,
                    match #data_type {
                        ::aether::variable::DataType::F32 => "0.0",
                        ::aether::variable::DataType::I32 | ::aether::variable::DataType::Usize => "0",
                        ::aether::variable::DataType::Bool => "false",
                        _ => "",
                    },
                    #doc,
                )
            },
        };
        if let Some(min) = &self.at_least {
            out = quote!(#out.at_least((#min) as f64));
        }
        if let Some(max) = &self.at_most {
            out = quote!(#out.at_most((#max) as f64));
        }
        if let Some(choices) = &self.one_of {
            out = quote!(#out.one_of(&#choices));
        }
        if !self.writers.is_empty() {
            let writers = &self.writers;
            out = quote! {
                #out.writers(
                    ::aether::control::Writers::NONE
                        #(.with(::aether::control::Writer::#writers))*
                )
            };
        }
        out
    }

    /// A compile-time check that `type = "..."` fits the field.
    fn type_check(&self) -> Option<TokenStream2> {
        let variant = self.data_type.as_ref()?;
        let ty = &self.ty;
        let message = format!(
            "#[param(type = \"{}\")] doesn't fit field `{}`'s type",
            self.data_type_name(),
            self.field
        );
        Some(quote! {
            const {
                assert!(
                    <#ty as ::aether::variable::ValueType>::DATA_TYPE.representation() as u8
                        == ::aether::variable::DataType::#variant.representation() as u8,
                    #message,
                );
            }
        })
    }

    fn data_type_name(&self) -> &'static str {
        let variant = self.data_type.as_ref().map(Ident::to_string);
        TYPES
            .iter()
            .find(|(_, v)| Some(*v) == variant.as_deref())
            .map_or("", |(name, _)| name)
    }
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.ident.span(),
            "#[derive(BlockParams)] only works on structs",
        ));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new(
            input.ident.span(),
            "#[derive(BlockParams)] needs a struct with named fields",
        ));
    };

    let mut params = Vec::new();
    for field in &fields.named {
        if let Some(param) = parse_field(field)? {
            if params
                .iter()
                .any(|p: &Param| p.id.value() == param.id.value())
            {
                return Err(syn::Error::new(
                    param.id.span(),
                    format!("two params have the id '{}'", param.id.value()),
                ));
            }
            params.push(param);
        }
    }

    let descriptors = params.iter().map(Param::descriptor);
    let type_checks = params.iter().filter_map(Param::type_check);
    let values = params.iter().map(|p| {
        let (name, field, ty) = (&p.id, &p.field, &p.ty);
        quote! {
            #name => ::core::option::Option::Some(
                <#ty as ::aether::variable::ValueType>::to_value(&self.#field),
            ),
        }
    });
    let applies = params.iter().filter(|p| p.settable()).map(|p| {
        let (name, field, ty) = (&p.id, &p.field, &p.ty);
        let descriptor = p.descriptor();
        let on_change = p.on_change.as_ref().map(|method| quote!(self.#method();));
        quote! {
            #name => {
                let value = #descriptor.coerce(value)?;
                self.#field = <#ty as ::aether::variable::ValueType>::from_value(&value)?;
                #on_change
                ::core::result::Result::Ok(())
            }
        }
    });
    let reads = params.iter().map(|p| {
        let (name, field, ty) = (&p.id, &p.field, &p.ty);
        quote!(self.#field = ctx.get::<#ty>(#name)?;)
    });

    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics ::aether::catalog::BlockParams for #ident #ty_generics #where_clause {
            fn param_descriptors() -> ::std::vec::Vec<::aether::catalog::ParamDescriptor> {
                #(#type_checks)*
                ::std::vec![#(#descriptors),*]
            }

            fn param_value(&self, name: &str) -> ::core::option::Option<::aether::variable::Value> {
                match name {
                    #(#values)*
                    _ => ::core::option::Option::None,
                }
            }

            #[allow(unused_variables)]
            fn apply_param(
                &mut self,
                name: &str,
                value: &::aether::variable::Value,
            ) -> ::core::result::Result<(), ::aether::control::ParamError> {
                match name {
                    #(#applies)*
                    _ => ::core::result::Result::Err(::aether::control::ParamError::Unknown),
                }
            }

            #[allow(unused_variables)]
            fn read_params(
                &mut self,
                ctx: &::aether::catalog::BuildContext,
            ) -> ::core::result::Result<(), ::aether::spec::LoadError> {
                #(#reads)*
                ::core::result::Result::Ok(())
            }
        }
    })
}

/// The param a field declares, if it has a `#[param]` attribute.
fn parse_field(field: &syn::Field) -> syn::Result<Option<Param>> {
    let Some(attr) = field.attrs.iter().find(|a| a.path().is_ident("param")) else {
        return Ok(None);
    };
    let ident = field.ident.clone().expect("named fields have names");
    let mut param = Param {
        id: LitStr::new(&ident.to_string(), ident.span()),
        field: ident,
        ty: field.ty.clone(),
        data_type: None,
        doc: LitStr::new(&doc_comment(&field.attrs), Span::call_site()),
        writers: Vec::new(),
        value: None,
        suggested: None,
        at_least: None,
        at_most: None,
        one_of: None,
        on_change: None,
    };
    // A bare `#[param]` is a plain required param.
    if matches!(attr.meta, Meta::Path(_)) {
        return Ok(Some(param));
    }
    let (mut live, mut owned, mut writers) = (false, false, None::<Vec<Ident>>);
    attr.parse_nested_meta(|meta| {
        let key = meta
            .path
            .get_ident()
            .map(Ident::to_string)
            .unwrap_or_default();
        match key.as_str() {
            "id" => param.id = meta.value()?.parse()?,
            "type" => {
                let name: LitStr = meta.value()?.parse()?;
                let variant = TYPES
                    .iter()
                    .find(|(n, _)| *n == name.value())
                    .ok_or_else(|| {
                        let names: Vec<_> = TYPES.iter().map(|(n, _)| *n).collect();
                        syn::Error::new(
                            name.span(),
                            format!("unknown type (expected one of: {})", names.join(", ")),
                        )
                    })?;
                param.data_type = Some(Ident::new(variant.1, name.span()));
            }
            "value" => param.value = Some(value_text(&meta.value()?.parse()?)?),
            "live" => {
                live = if meta.input.peek(syn::Token![=]) {
                    meta.value()?.parse::<syn::LitBool>()?.value
                } else {
                    true
                };
            }
            "writers" => {
                let list: ExprArray = meta.value()?.parse()?;
                let mut variants = Vec::new();
                for item in &list.elems {
                    let name = string_literal(item)?;
                    let variant = WRITERS
                        .iter()
                        .find(|(n, _)| *n == name.value())
                        .ok_or_else(|| {
                            syn::Error::new(
                                name.span(),
                                "unknown writer (expected one of: external, graph, owner)",
                            )
                        })?;
                    variants.push(Ident::new(variant.1, name.span()));
                }
                if variants.is_empty() {
                    return Err(syn::Error::new(
                        list.span(),
                        "an empty writers list would mean the param isn't live; leave writers out instead",
                    ));
                }
                writers = Some(variants);
            }
            "owned" => owned = true,
            "suggested" => param.suggested = Some(value_text(&meta.value()?.parse()?)?),
            "doc" => param.doc = meta.value()?.parse()?,
            "at_least" => param.at_least = Some(meta.value()?.parse()?),
            "at_most" => param.at_most = Some(meta.value()?.parse()?),
            "one_of" => param.one_of = Some(meta.value()?.parse()?),
            "on_change" => param.on_change = Some(meta.value()?.parse()?),
            "name" => return Err(meta.error("`name` is now `id`, as in a spec variable")),
            "default" => {
                return Err(meta.error(
                    "`default` is now `value`, as in a spec variable (a param with a value is optional)",
                ));
            }
            "access" => {
                return Err(meta.error(
                    "`access` is for spec variables; a param's value is always its block's field",
                ));
            }
            _ => {
                return Err(meta.error(
                    "unknown param attribute (expected id, type, value, live, writers, doc, at_least, at_most, one_of, owned, suggested, or on_change)",
                ));
            }
        }
        Ok(())
    })?;
    param.writers = match (writers, owned) {
        (Some(_), true) => {
            return Err(syn::Error::new(
                attr.span(),
                "`owned` is shorthand for writers = [\"owner\"]; give one or the other",
            ));
        }
        (Some(writers), false) => writers,
        (None, true) => vec![Ident::new("Owner", Span::call_site())],
        (None, false) if live => vec![
            Ident::new("External", Span::call_site()),
            Ident::new("Graph", Span::call_site()),
        ],
        (None, false) => Vec::new(),
    };
    if param.value.is_some() && param.suggested.is_some() {
        return Err(syn::Error::new(
            attr.span(),
            "a param has either a value (optional) or a suggested value (required), not both",
        ));
    }
    if param.on_change.is_some() && !param.settable() {
        return Err(syn::Error::new(
            attr.span(),
            "on_change only applies to a live param that code or the graph may set",
        ));
    }
    Ok(Some(param))
}

/// A value as the text a spec holds: a string literal as it is, and a
/// number, bool, or list of them as written.
fn value_text(expr: &Expr) -> syn::Result<LitStr> {
    fn text(expr: &Expr) -> syn::Result<String> {
        match expr {
            Expr::Lit(syn::ExprLit { lit, .. }) => match lit {
                syn::Lit::Str(s) => Ok(s.value()),
                syn::Lit::Int(i) => Ok(i.base10_digits().to_string()),
                syn::Lit::Float(f) => Ok(f.base10_digits().to_string()),
                syn::Lit::Bool(b) => Ok(b.value.to_string()),
                _ => Err(syn::Error::new(
                    lit.span(),
                    "expected a number, bool, or string",
                )),
            },
            Expr::Unary(syn::ExprUnary {
                op: syn::UnOp::Neg(_),
                expr,
                ..
            }) => Ok(format!("-{}", text(expr)?)),
            Expr::Array(list) => {
                let items: syn::Result<Vec<_>> = list.elems.iter().map(text).collect();
                Ok(items?.join(", "))
            }
            Expr::Group(group) => text(&group.expr),
            _ => Err(syn::Error::new(
                expr.span(),
                "expected a literal value, such as 1.0, -3, true, \"text\", or [1, 2]",
            )),
        }
    }
    Ok(LitStr::new(&text(expr)?, expr.span()))
}

fn string_literal(expr: &Expr) -> syn::Result<LitStr> {
    match expr {
        Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) => Ok(s.clone()),
        _ => Err(syn::Error::new(
            expr.span(),
            "expected a string, such as \"external\"",
        )),
    }
}

/// The field's `///` comments, joined into one line.
fn doc_comment(attrs: &[syn::Attribute]) -> String {
    let lines: Vec<String> = attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .filter_map(|a| match &a.meta {
            Meta::NameValue(nv) => match &nv.value {
                Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                }) => Some(s.value().trim().to_string()),
                _ => None,
            },
            _ => None,
        })
        .filter(|line| !line.is_empty())
        .collect();
    lines.join(" ")
}
