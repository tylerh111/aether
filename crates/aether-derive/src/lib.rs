//! `#[derive(BlockParams)]`: declare an Aether block's params on its
//! struct fields.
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
//!     #[param(live, default = "1.0", at_least = 0.0)]
//!     limit: f32,
//!     // ports and other state need no attribute
//! }
//! ```
//!
//! | Attribute | Means |
//! |-----------|-------|
//! | `live` | The param can change while the block runs. |
//! | `owned` | The block changes it itself: readable, not settable from outside (implies `live`). |
//! | `default = "text"` | The param is optional, with this default. Without it the param is required. |
//! | `suggested = "text"` | For a required param, the value a front end pre-fills. Defaults to a zero value of the type. |
//! | `at_least = n`, `at_most = n` | Limits on a number, or on every number in a list. |
//! | `one_of = ["a", "b"]` | The allowed strings. |
//! | `name = "text"` | The param's name, if not the field's. |
//! | `doc = "text"` | The param's docs, if not the field's `///` comments. |
//! | `on_change = method` | Calls `self.method()` after a live change is applied. |

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Expr, ExprArray, Fields, Ident, LitStr, Meta, Type, parse_macro_input,
};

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
    name: LitStr,
    doc: LitStr,
    live: bool,
    owned: bool,
    default: Option<LitStr>,
    suggested: Option<LitStr>,
    at_least: Option<Expr>,
    at_most: Option<Expr>,
    one_of: Option<ExprArray>,
    on_change: Option<Ident>,
}

impl Param {
    /// The expression building this param's `ParamDescriptor`.
    fn descriptor(&self) -> TokenStream2 {
        let Param { name, ty, doc, .. } = self;
        let data_type = quote!(<#ty as ::aether::variable::ValueType>::DATA_TYPE);
        let mut out = match (&self.default, &self.suggested) {
            (Some(default), _) => quote! {
                ::aether::catalog::ParamDescriptor::optional(#name, #data_type, #default, #doc)
            },
            (None, Some(suggested)) => quote! {
                ::aether::catalog::ParamDescriptor::required(#name, #data_type, #suggested, #doc)
            },
            (None, None) => quote! {
                ::aether::catalog::ParamDescriptor::required(
                    #name,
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
        if self.owned {
            out = quote!(#out.owned());
        } else if self.live {
            out = quote!(#out.live());
        }
        out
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
                .any(|p: &Param| p.name.value() == param.name.value())
            {
                return Err(syn::Error::new(
                    param.name.span(),
                    format!("two params are named '{}'", param.name.value()),
                ));
            }
            params.push(param);
        }
    }

    let descriptors = params.iter().map(Param::descriptor);
    let values = params.iter().map(|p| {
        let (name, field, ty) = (&p.name, &p.field, &p.ty);
        quote! {
            #name => ::core::option::Option::Some(
                <#ty as ::aether::variable::ValueType>::to_value(&self.#field),
            ),
        }
    });
    let applies = params.iter().filter(|p| p.live && !p.owned).map(|p| {
        let (name, field, ty) = (&p.name, &p.field, &p.ty);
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
        let (name, field, ty) = (&p.name, &p.field, &p.ty);
        quote!(self.#field = ctx.get::<#ty>(#name)?;)
    });

    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics ::aether::catalog::BlockParams for #ident #ty_generics #where_clause {
            fn param_descriptors() -> ::std::vec::Vec<::aether::catalog::ParamDescriptor> {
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
        name: LitStr::new(&ident.to_string(), ident.span()),
        field: ident,
        ty: field.ty.clone(),
        doc: LitStr::new(&doc_comment(&field.attrs), Span::call_site()),
        live: false,
        owned: false,
        default: None,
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
    attr.parse_nested_meta(|meta| {
        let key = meta
            .path
            .get_ident()
            .map(Ident::to_string)
            .unwrap_or_default();
        match key.as_str() {
            "live" => param.live = true,
            "owned" => {
                param.owned = true;
                param.live = true;
            }
            "default" => param.default = Some(meta.value()?.parse()?),
            "suggested" => param.suggested = Some(meta.value()?.parse()?),
            "name" => param.name = meta.value()?.parse()?,
            "doc" => param.doc = meta.value()?.parse()?,
            "at_least" => param.at_least = Some(meta.value()?.parse()?),
            "at_most" => param.at_most = Some(meta.value()?.parse()?),
            "one_of" => param.one_of = Some(meta.value()?.parse()?),
            "on_change" => param.on_change = Some(meta.value()?.parse()?),
            _ => {
                return Err(meta.error(
                    "unknown param attribute (expected live, owned, default, suggested, name, doc, at_least, at_most, one_of, or on_change)",
                ));
            }
        }
        Ok(())
    })?;
    if param.default.is_some() && param.suggested.is_some() {
        return Err(syn::Error::new(
            attr.span(),
            "a param has either a default (optional) or a suggested value (required), not both",
        ));
    }
    if param.on_change.is_some() && (param.owned || !param.live) {
        return Err(syn::Error::new(
            attr.span(),
            "on_change only applies to a live param that isn't owned",
        ));
    }
    Ok(Some(param))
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
