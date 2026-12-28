use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, FnArg, ItemFn, Pat, ReturnType, Type};

fn last_segment(kind: &Type) -> Option<String> {
    let kind = match kind {
        Type::Reference(reference) => &*reference.elem,
        other => other,
    };
    match kind {
        Type::Path(path) => Some(path.path.segments.last()?.ident.to_string()),
        _ => None,
    }
}

/// The name the interface uses, as Tauri derives it: `job_id` -> `jobId`.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.trim_start_matches('_').chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Marks a native command and adds a caller for it: a hidden module of the same name with `run`,
/// which reads the arguments from JSON, and `ARGS`, their names.
///
/// This makes nothing reachable. Only the reviewed table in `server/commands.rs` does.
#[proc_macro_attribute]
pub fn command(_attributes: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    let name = &function.sig.ident;
    if !function.sig.generics.params.is_empty() {
        return syn::Error::new_spanned(&function.sig, "a server command cannot be generic")
            .to_compile_error()
            .into();
    }
    let (mut reads, mut passes, mut names) = (Vec::new(), Vec::new(), Vec::new());
    for (index, argument) in function.sig.inputs.iter().enumerate() {
        let FnArg::Typed(argument) = argument else {
            return syn::Error::new_spanned(argument, "a command is not a method")
                .to_compile_error()
                .into();
        };
        let Pat::Ident(pattern) = &*argument.pat else {
            return syn::Error::new_spanned(&argument.pat, "a command argument needs a name")
                .to_compile_error()
                .into();
        };
        let key = camel(&pattern.ident.to_string());
        let slot = quote::format_ident!("argument{index}");
        match last_segment(&argument.ty).as_deref() {
            Some("State") => passes.push(quote!(::deas_headless::Manager::state(&app))),
            Some("AppHandle") => passes.push(quote!(app.clone())),
            Some("WebviewWindow") => {
                passes.push(quote!(::deas_headless::WebviewWindow::new(app.clone())))
            }
            Some("Channel") => {
                reads.push(quote!(let #slot = call.channel(#key)?;));
                passes.push(quote!(#slot));
            }
            _ => {
                reads.push(quote!(let #slot = call.take(#key)?;));
                passes.push(quote!(#slot));
                names.push(key);
            }
        }
    }
    let fallible = matches!(&function.sig.output, ReturnType::Type(_, kind)
        if last_segment(kind).as_deref() == Some("Result"));
    let answer = if fallible {
        quote!(::deas_headless::call::answer(result))
    } else {
        quote!(::deas_headless::call::answer(Ok::<_, ()>(result)))
    };
    let body = if function.sig.asyncness.is_some() {
        quote! {
            let result = super::#name(#(#passes),*).await;
            #answer
        }
    } else {
        // Plain functions may wait for files or processes, so they never run on the network threads.
        quote! {
            ::deas_headless::async_runtime::spawn_blocking(move || {
                let result = super::#name(#(#passes),*);
                #answer
            })
            .await
            .unwrap_or_else(|_| Err("The command stopped unexpectedly".into()))
        }
    };
    quote! {
        #function
        #[doc(hidden)]
        #[allow(dead_code, unused_mut, unused_variables, clippy::unit_arg, clippy::let_unit_value)]
        pub(crate) mod #name {
            pub(crate) const ARGS: &[&str] = &[#(#names),*];
            pub(crate) fn run(mut call: ::deas_headless::call::Call) -> ::deas_headless::call::Reply {
                ::std::boxed::Box::pin(async move {
                    #(#reads)*
                    let app = call.app.clone();
                    #body
                })
            }
        }
    }
    .into()
}
