use crate::puffkin::plugin::{common::Locale as WitLocale, i18n::Host};
use crate::state::PluginHostState;
use puffkin_util::translation::{Locale as UtilLocale, add_translation_file, get_translation};

impl Host for PluginHostState {
    fn translate(&mut self, key: String, locale: WitLocale) -> wasmtime::Result<String> {
        let util_locale = wit_to_util_locale(locale);
        Ok(get_translation(&key, util_locale))
    }

    fn load_translations(
        &mut self,
        namespace: String,
        json: String,
        locale: WitLocale,
    ) -> wasmtime::Result<()> {
        let util_locale = wit_to_util_locale(locale);
        add_translation_file(namespace, json, util_locale);
        Ok(())
    }
}

#[expect(clippy::too_many_lines, reason = "one arm for each language")]
const fn wit_to_util_locale(locale: WitLocale) -> UtilLocale {
    match locale {
        WitLocale::AfZa => UtilLocale::AfZa,
        WitLocale::ArSa => UtilLocale::ArSa,
        WitLocale::AstEs => UtilLocale::AstEs,
        WitLocale::AzAz => UtilLocale::AzAz,
        WitLocale::BaRu => UtilLocale::BaRu,
        WitLocale::Bar => UtilLocale::Bar,
        WitLocale::BeBy => UtilLocale::BeBy,
        WitLocale::BgBg => UtilLocale::BgBg,
        WitLocale::BrFr => UtilLocale::BrFr,
        WitLocale::Brb => UtilLocale::Brb,
        WitLocale::BsBa => UtilLocale::BsBa,
        WitLocale::CaEs => UtilLocale::CaEs,
        WitLocale::CsCz => UtilLocale::CsCz,
        WitLocale::CyGb => UtilLocale::CyGb,
        WitLocale::DaDk => UtilLocale::DaDk,
        WitLocale::DeAt => UtilLocale::DeAt,
        WitLocale::DeCh => UtilLocale::DeCh,
        WitLocale::DeDe => UtilLocale::DeDe,
        WitLocale::ElGr => UtilLocale::ElGr,
        WitLocale::EnAu => UtilLocale::EnAu,
        WitLocale::EnCa => UtilLocale::EnCa,
        WitLocale::EnGb => UtilLocale::EnGb,
        WitLocale::EnNz => UtilLocale::EnNz,
        WitLocale::EnPt => UtilLocale::EnPt,
        WitLocale::EnUd => UtilLocale::EnUd,
        WitLocale::EnUs => UtilLocale::EnUs,
        WitLocale::Enp => UtilLocale::Enp,
        WitLocale::Enws => UtilLocale::Enws,
        WitLocale::EoUy => UtilLocale::EoUy,
        WitLocale::EsAr => UtilLocale::EsAr,
        WitLocale::EsCl => UtilLocale::EsCl,
        WitLocale::EsEc => UtilLocale::EsEc,
        WitLocale::EsEs => UtilLocale::EsEs,
        WitLocale::EsMx => UtilLocale::EsMx,
        WitLocale::EsUy => UtilLocale::EsUy,
        WitLocale::EsVe => UtilLocale::EsVe,
        WitLocale::Esan => UtilLocale::Esan,
        WitLocale::EtEe => UtilLocale::EtEe,
        WitLocale::EuEs => UtilLocale::EuEs,
        WitLocale::FaIr => UtilLocale::FaIr,
        WitLocale::FiFi => UtilLocale::FiFi,
        WitLocale::FilPh => UtilLocale::FilPh,
        WitLocale::FoFo => UtilLocale::FoFo,
        WitLocale::FrCa => UtilLocale::FrCa,
        WitLocale::FrFr => UtilLocale::FrFr,
        WitLocale::FraDe => UtilLocale::FraDe,
        WitLocale::FurIt => UtilLocale::FurIt,
        WitLocale::FyNl => UtilLocale::FyNl,
        WitLocale::GaIe => UtilLocale::GaIe,
        WitLocale::GdGb => UtilLocale::GdGb,
        WitLocale::GlEs => UtilLocale::GlEs,
        WitLocale::HawUs => UtilLocale::HawUs,
        WitLocale::HeIl => UtilLocale::HeIl,
        WitLocale::HiIn => UtilLocale::HiIn,
        WitLocale::HrHr => UtilLocale::HrHr,
        WitLocale::HuHu => UtilLocale::HuHu,
        WitLocale::HyAm => UtilLocale::HyAm,
        WitLocale::IdId => UtilLocale::IdId,
        WitLocale::IgNg => UtilLocale::IgNg,
        WitLocale::IoEn => UtilLocale::IoEn,
        WitLocale::IsIs => UtilLocale::IsIs,
        WitLocale::Isv => UtilLocale::Isv,
        WitLocale::ItIt => UtilLocale::ItIt,
        WitLocale::JaJp => UtilLocale::JaJp,
        WitLocale::JboEn => UtilLocale::JboEn,
        WitLocale::KaGe => UtilLocale::KaGe,
        WitLocale::KkKz => UtilLocale::KkKz,
        WitLocale::KnIn => UtilLocale::KnIn,
        WitLocale::KoKr => UtilLocale::KoKr,
        WitLocale::Ksh => UtilLocale::Ksh,
        WitLocale::KwGb => UtilLocale::KwGb,
        WitLocale::LaLa => UtilLocale::LaLa,
        WitLocale::LbLu => UtilLocale::LbLu,
        WitLocale::LiLi => UtilLocale::LiLi,
        WitLocale::Lmo => UtilLocale::Lmo,
        WitLocale::LoLa => UtilLocale::LoLa,
        WitLocale::LolUs => UtilLocale::LolUs,
        WitLocale::LtLt => UtilLocale::LtLt,
        WitLocale::LvLv => UtilLocale::LvLv,
        WitLocale::Lzh => UtilLocale::Lzh,
        WitLocale::MkMk => UtilLocale::MkMk,
        WitLocale::MnMn => UtilLocale::MnMn,
        WitLocale::MsMy => UtilLocale::MsMy,
        WitLocale::MtMt => UtilLocale::MtMt,
        WitLocale::Nah => UtilLocale::Nah,
        WitLocale::NdsDe => UtilLocale::NdsDe,
        WitLocale::NlBe => UtilLocale::NlBe,
        WitLocale::NlNl => UtilLocale::NlNl,
        WitLocale::NnNo => UtilLocale::NnNo,
        WitLocale::NoNo => UtilLocale::NoNo,
        WitLocale::OcFr => UtilLocale::OcFr,
        WitLocale::Ovd => UtilLocale::Ovd,
        WitLocale::PlPl => UtilLocale::PlPl,
        WitLocale::PtBr => UtilLocale::PtBr,
        WitLocale::PtPt => UtilLocale::PtPt,
        WitLocale::QyaAa => UtilLocale::QyaAa,
        WitLocale::RoRo => UtilLocale::RoRo,
        WitLocale::Rpr => UtilLocale::Rpr,
        WitLocale::RuRu => UtilLocale::RuRu,
        WitLocale::RyUa => UtilLocale::RyUa,
        WitLocale::SahSah => UtilLocale::SahSah,
        WitLocale::SeNo => UtilLocale::SeNo,
        WitLocale::SkSk => UtilLocale::SkSk,
        WitLocale::SlSi => UtilLocale::SlSi,
        WitLocale::SoSo => UtilLocale::SoSo,
        WitLocale::SqAl => UtilLocale::SqAl,
        WitLocale::SrCs => UtilLocale::SrCs,
        WitLocale::SrSp => UtilLocale::SrSp,
        WitLocale::SvSe => UtilLocale::SvSe,
        WitLocale::Sxu => UtilLocale::Sxu,
        WitLocale::Szl => UtilLocale::Szl,
        WitLocale::TaIn => UtilLocale::TaIn,
        WitLocale::ThTh => UtilLocale::ThTh,
        WitLocale::TlPh => UtilLocale::TlPh,
        WitLocale::TlhAa => UtilLocale::TlhAa,
        WitLocale::Tok => UtilLocale::Tok,
        WitLocale::TrTr => UtilLocale::TrTr,
        WitLocale::TtRu => UtilLocale::TtRu,
        WitLocale::UkUa => UtilLocale::UkUa,
        WitLocale::ValEs => UtilLocale::ValEs,
        WitLocale::VecIt => UtilLocale::VecIt,
        WitLocale::ViVn => UtilLocale::ViVn,
        WitLocale::YiDe => UtilLocale::YiDe,
        WitLocale::YoNg => UtilLocale::YoNg,
        WitLocale::ZhCn => UtilLocale::ZhCn,
        WitLocale::ZhHk => UtilLocale::ZhHk,
        WitLocale::ZhTw => UtilLocale::ZhTw,
        WitLocale::ZlmArab => UtilLocale::ZlmArab,
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use crate::commands::map_util_locale_to_wit;

    #[test]
    fn every_language_stays_the_same() {
        let wit = include_str!("../../puffkin-plugin-wit/v0.2/common.wit");
        let (_, languages) = wit.split_once("enum locale {").expect("no languages");
        let (languages, _) = languages.split_once('}').expect("no end");
        let names = languages.split(',').map(str::trim);
        let names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
        assert!(names.len() > 100);
        for name in names {
            let locale = UtilLocale::from_str(&name.replace('-', "_")).expect(name);
            let of_plugin = map_util_locale_to_wit(locale);
            assert_eq!(wit_to_util_locale(of_plugin), locale, "{name}");
        }
    }

    #[test]
    fn languages_do_not_overwrite_each_other() -> wasmtime::Result<()> {
        let mut plugin = PluginHostState::new();
        let texts = [
            (WitLocale::EnUs, "Hello"),
            (WitLocale::DeDe, "Hallo"),
            (WitLocale::ZhCn, "你好"),
        ];
        for (namespace, order) in [("i18n_first", [0, 1, 2]), ("i18n_last", [2, 1, 0])] {
            for (locale, text) in order.map(|index| texts[index]) {
                let json = format!(r#"{{"greeting":"{text}"}}"#);
                plugin.load_translations(namespace.into(), json, locale)?;
            }
            for (locale, text) in texts {
                let key = format!("{namespace}:greeting");
                assert_eq!(plugin.translate(key, locale)?, text);
            }
        }
        Ok(())
    }
}
