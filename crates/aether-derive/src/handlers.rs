//! `#[block]`: writes `Block::handlers` and `Block::handle` from
//! `#[on(flow, channel)]` attributes on a `Block` impl's functions.

use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Ident, ImplItem, ImplItemFn, ItemImpl, ReturnType, Token};

/// `direct, "data"` or `indirect, some::CHANNEL`.
struct On {
    flow: Ident,
    channel: Expr,
}

impl Parse for On {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let flow: Ident = input.parse()?;
        if flow != "direct" && flow != "indirect" {
            return Err(syn::Error::new(
                flow.span(),
                "the flow must be `direct` or `indirect`",
            ));
        }
        input.parse::<Token![,]>()?;
        let channel: Expr = input.parse()?;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
        Ok(On { flow, channel })
    }
}

/// One function of the block, and how to call it.
struct Function {
    flow: Ident,
    channel: TokenStream2,
    call: TokenStream2,
}

/// Trait methods a function may be: they stay in the `Block` impl.
const TRAIT_METHODS: [&str; 2] = ["work", "handle_messages"];

pub(crate) fn expand(mut item: ItemImpl) -> syn::Result<TokenStream2> {
    let Some((_, trait_path, _)) = &item.trait_ else {
        return Err(syn::Error::new(
            item.span(),
            "#[block] goes on an `impl Block for ...`",
        ));
    };
    if trait_path.segments.last().map(|s| s.ident.to_string()) != Some("Block".into()) {
        return Err(syn::Error::new(
            trait_path.span(),
            "#[block] goes on an `impl Block for ...`",
        ));
    }

    let mut functions = Vec::new();
    let mut moved: Vec<ImplItemFn> = Vec::new();
    let mut kept = Vec::new();
    let mut has_work = false;
    let mut has_handle_messages = false;
    for impl_item in std::mem::take(&mut item.items) {
        let ImplItem::Fn(mut f) = impl_item else {
            kept.push(impl_item);
            continue;
        };
        let name = f.sig.ident.to_string();
        if name == "handlers" || name == "handle" {
            return Err(syn::Error::new(
                f.sig.ident.span(),
                format!("#[block] writes `{name}`; remove it, or remove #[block]"),
            ));
        }
        let mut on = None;
        let mut attrs = Vec::new();
        for attr in f.attrs.drain(..) {
            if attr.path().is_ident("on") {
                if on.is_some() {
                    return Err(syn::Error::new(
                        attr.span(),
                        "a function can be for one channel only",
                    ));
                }
                on = Some(attr.parse_args::<On>()?);
            } else {
                attrs.push(attr);
            }
        }
        f.attrs = attrs;
        let is_trait_method = TRAIT_METHODS.contains(&name.as_str());
        match on {
            Some(on) => {
                let channel = &on.channel;
                functions.push(Function {
                    channel: quote!(#channel),
                    flow: on.flow,
                    call: call(&f)?,
                });
                if is_trait_method {
                    kept.push(ImplItem::Fn(f));
                } else {
                    moved.push(f);
                }
            }
            None => {
                has_work |= name == "work";
                has_handle_messages |= name == "handle_messages";
                kept.push(ImplItem::Fn(f));
            }
        }
    }

    if !functions.iter().any(|f| f.flow == "direct") && has_work {
        functions.insert(
            0,
            Function {
                flow: format_ident!("direct"),
                channel: quote!(::aether::channel::DATA),
                call: quote!(self.work()),
            },
        );
    }
    if has_handle_messages && !functions.iter().any(|f| f.flow == "indirect") {
        functions.push(Function {
            flow: format_ident!("indirect"),
            channel: quote!(::aether::channel::MESSAGES),
            call: quote!({
                self.handle_messages();
                ::aether::WorkStatus::Idle
            }),
        });
    }

    let handlers = functions.iter().map(|f| {
        let channel = &f.channel;
        let flow = if f.flow == "direct" {
            quote!(::aether::channel::Flow::Direct)
        } else {
            quote!(::aether::channel::Flow::Indirect)
        };
        quote!(::aether::Handler::new(#flow, #channel))
    });
    let arms = functions.iter().enumerate().map(|(i, f)| {
        let call = &f.call;
        quote!(#i => #call,)
    });
    let handlers_fn: ImplItem = syn::parse_quote! {
        fn handlers(&self) -> ::std::vec::Vec<::aether::Handler> {
            ::std::vec![#(#handlers),*]
        }
    };
    let handle_fn: ImplItem = syn::parse_quote! {
        #[allow(unused_variables)]
        fn handle(
            &mut self,
            handler: usize,
            cx: &mut ::aether::ChannelCx<'_>,
        ) -> ::aether::WorkStatus {
            match handler {
                #(#arms)*
                _ => ::aether::WorkStatus::Idle,
            }
        }
    };
    kept.push(handlers_fn);
    kept.push(handle_fn);
    item.items = kept;

    let self_ty = &item.self_ty;
    let (impl_generics, _, where_clause) = item.generics.split_for_impl();
    let inherent = if moved.is_empty() {
        quote!()
    } else {
        quote! {
            impl #impl_generics #self_ty #where_clause {
                #(#moved)*
            }
        }
    };
    Ok(quote! {
        #item
        #inherent
    })
}

/// The expression that calls `f` and gives a `WorkStatus`: `f` may take
/// the `ChannelCx` or not, and may return a `WorkStatus` or nothing (then
/// `Idle`).
fn call(f: &ImplItemFn) -> syn::Result<TokenStream2> {
    let name = &f.sig.ident;
    let mut inputs = f.sig.inputs.iter();
    match inputs.next() {
        Some(FnArg::Receiver(r)) if r.mutability.is_some() && r.reference.is_some() => {}
        _ => {
            return Err(syn::Error::new(
                f.sig.span(),
                "a channel's function takes `&mut self`",
            ));
        }
    }
    let args = match inputs.len() {
        0 => quote!(),
        1 => quote!(cx),
        _ => {
            return Err(syn::Error::new(
                f.sig.inputs.span(),
                "a channel's function takes `&mut self` and, optionally, `cx: &mut ChannelCx`",
            ));
        }
    };
    Ok(match &f.sig.output {
        ReturnType::Default => quote!({
            self.#name(#args);
            ::aether::WorkStatus::Idle
        }),
        ReturnType::Type(..) => quote!(self.#name(#args)),
    })
}
