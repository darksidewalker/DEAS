use proc_macro::TokenStream;

/// Marks a native command. The function stays as written: until the server has its reviewed
/// command list (PLAN B-01b), nothing generated here makes it callable from outside.
#[proc_macro_attribute]
pub fn command(_attributes: TokenStream, item: TokenStream) -> TokenStream {
    item
}
