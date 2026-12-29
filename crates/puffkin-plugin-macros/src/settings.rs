//! `#[derive(Settings)]`

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DataEnum, DataStruct, DeriveInput, Error, Expr, ExprLit, Fields, Ident, Lit,
    LitStr, Meta, Result, ext::IdentExt,
};

const DEFAULT_FILE: &str = "settings.toml";

pub fn derive(input: &DeriveInput) -> Result<TokenStream> {
    match &input.data {
        Data::Struct(data) => derive_struct(input, data),
        Data::Enum(data) => derive_enum(input, data),
        Data::Union(_) => Err(Error::new_spanned(input, "a union cannot be a setting")),
    }
}

fn derive_struct(input: &DeriveInput, data: &DataStruct) -> Result<TokenStream> {
    let Fields::Named(fields) = &data.fields else {
        return Err(Error::new_spanned(input, "settings need a name each"));
    };
    let fields = &fields.named;
    let idents: Vec<_> = fields
        .iter()
        .filter_map(|field| field.ident.as_ref())
        .collect();
    let keys: Vec<_> = idents
        .iter()
        .map(|ident| ident.unraw().to_string())
        .collect();
    let comments: Vec<_> = fields.iter().map(|field| comment(&field.attrs)).collect();
    let defaults = fields
        .iter()
        .map(|field| {
            let default = field
                .attrs
                .iter()
                .find(|attr| attr.path().is_ident("default"));
            default.map_or_else(
                || Ok(quote!(::core::default::Default::default())),
                |default| default.parse_args().map(|default| convert(&default)),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let values: Vec<_> = (0..fields.len())
        .map(|index| format_ident!("value_{index}"))
        .collect();
    let name = &input.ident;
    let file = file(&input.attrs)?;
    let comment = comment(&input.attrs);
    Ok(quote! {
        impl ::core::default::Default for #name {
            fn default() -> Self {
                Self { #(#idents: #defaults),* }
            }
        }

        impl ::puffkin_plugin_api::settings::Setting for #name {
            fn read(
                item: &::puffkin_plugin_api::settings::Item,
                reader: &mut ::puffkin_plugin_api::settings::Reader<'_>,
            ) -> ::core::option::Option<Self> {
                let table = reader.table(item, &[#(#keys),*])?;
                let default = <Self as ::core::default::Default>::default();
                #(let #values = reader.field(table, #keys, default.#idents);)*
                ::core::option::Option::Some(Self { #(#idents: #values?),* })
            }

            fn write(&self) -> ::puffkin_plugin_api::settings::Item {
                ::puffkin_plugin_api::settings::new_table(|table, writer| self.update(table, writer))
            }

            fn update(
                &self,
                table: &mut ::puffkin_plugin_api::settings::Item,
                writer: &mut ::puffkin_plugin_api::settings::Writer,
            ) {
                #(writer.field(table, #keys, #comments, &self.#idents);)*
            }
        }

        impl ::puffkin_plugin_api::settings::Settings for #name {
            const FILE: &'static str = #file;
            const COMMENT: &'static str = #comment;
        }
    })
}

fn derive_enum(input: &DeriveInput, data: &DataEnum) -> Result<TokenStream> {
    let mut idents = Vec::new();
    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(Error::new_spanned(
                variant,
                "only variants without fields can be a setting",
            ));
        }
        idents.push(&variant.ident);
    }
    let names: Vec<_> = idents.iter().map(|ident| snake_case(ident)).collect();
    let quoted: Vec<_> = names.iter().map(|name| format!("\"{name}\"")).collect();
    let expected = match &quoted[..] {
        [] => {
            return Err(Error::new_spanned(
                input,
                "an enum needs variants to be a setting",
            ));
        }
        [only] => only.clone(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    };
    let name = &input.ident;
    Ok(quote! {
        impl ::puffkin_plugin_api::settings::Setting for #name {
            fn read(
                item: &::puffkin_plugin_api::settings::Item,
                reader: &mut ::puffkin_plugin_api::settings::Reader<'_>,
            ) -> ::core::option::Option<Self> {
                match item.as_str() {
                    #(::core::option::Option::Some(#names) => ::core::option::Option::Some(Self::#idents),)*
                    _ => reader.mistake(item, #expected),
                }
            }

            fn write(&self) -> ::puffkin_plugin_api::settings::Item {
                ::puffkin_plugin_api::settings::value(match self {
                    #(Self::#idents => #names,)*
                })
            }
        }
    })
}

/// Lets a plugin write `"text"` for a `String` and `[...]` for a `Vec`.
fn convert(default: &Expr) -> TokenStream {
    match default {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => quote!(#text.into()),
        Expr::Array(array) => {
            let items = array.elems.iter().map(convert);
            quote!(::std::vec![#(#items),*])
        }
        default => quote!(#default),
    }
}

/// The doc comment, with the space before each line.
fn comment(attrs: &[Attribute]) -> String {
    let lines = attrs.iter().filter_map(|attr| match &attr.meta {
        Meta::NameValue(doc) if doc.path.is_ident("doc") => match &doc.value {
            Expr::Lit(ExprLit {
                lit: Lit::Str(line),
                ..
            }) => Some(line.value()),
            _ => None,
        },
        _ => None,
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn file(attrs: &[Attribute]) -> Result<String> {
    let mut file = DEFAULT_FILE.to_owned();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("settings")) {
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("file") {
                return Err(meta.error("only `file` can be set"));
            }
            file = meta.value()?.parse::<LitStr>()?.value();
            Ok(())
        })?;
    }
    Ok(file)
}

fn snake_case(ident: &Ident) -> String {
    let mut name = String::new();
    for letter in ident.unraw().to_string().chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push('_');
        }
        name.extend(letter.to_lowercase());
    }
    name
}
