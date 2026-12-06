//! Countries as Search Console names them (ISO 3166-1 alpha-3, lower case) and as the rest of
//! the admin does (alpha-2, upper case), and the language most people of a country search in.

/// `alpha-3 alpha-2` pairs.
const PAIRS: &str = "AFG AF ALA AX ALB AL DZA DZ ASM AS AND AD AGO AO AIA AI ATA AQ ATG AG ARG AR ARM AM ABW AW AUS AU AUT AT AZE AZ \
BHS BS BHR BH BGD BD BRB BB BLR BY BEL BE BLZ BZ BEN BJ BMU BM BTN BT BOL BO BES BQ BIH BA BWA BW BVT BV BRA BR IOT IO BRN BN BGR BG \
BFA BF BDI BI CPV CV KHM KH CMR CM CAN CA CYM KY CAF CF TCD TD CHL CL CHN CN CXR CX CCK CC COL CO COM KM COG CG COD CD COK CK CRI CR \
CIV CI HRV HR CUB CU CUW CW CYP CY CZE CZ DNK DK DJI DJ DMA DM DOM DO ECU EC EGY EG SLV SV GNQ GQ ERI ER EST EE SWZ SZ ETH ET FLK FK \
FRO FO FJI FJ FIN FI FRA FR GUF GF PYF PF ATF TF GAB GA GMB GM GEO GE DEU DE GHA GH GIB GI GRC GR GRL GL GRD GD GLP GP GUM GU GTM GT \
GGY GG GIN GN GNB GW GUY GY HTI HT HMD HM VAT VA HND HN HKG HK HUN HU ISL IS IND IN IDN ID IRN IR IRQ IQ IRL IE IMN IM ISR IL ITA IT \
JAM JM JPN JP JEY JE JOR JO KAZ KZ KEN KE KIR KI PRK KP KOR KR KWT KW KGZ KG LAO LA LVA LV LBN LB LSO LS LBR LR LBY LY LIE LI LTU LT \
LUX LU MAC MO MDG MG MWI MW MYS MY MDV MV MLI ML MLT MT MHL MH MTQ MQ MRT MR MUS MU MYT YT MEX MX FSM FM MDA MD MCO MC MNG MN MNE ME \
MSR MS MAR MA MOZ MZ MMR MM NAM NA NRU NR NPL NP NLD NL NCL NC NZL NZ NIC NI NER NE NGA NG NIU NU NFK NF MKD MK MNP MP NOR NO OMN OM \
PAK PK PLW PW PSE PS PAN PA PNG PG PRY PY PER PE PHL PH PCN PN POL PL PRT PT PRI PR QAT QA REU RE ROU RO RUS RU RWA RW BLM BL SHN SH \
KNA KN LCA LC MAF MF SPM PM VCT VC WSM WS SMR SM STP ST SAU SA SEN SN SRB RS SYC SC SLE SL SGP SG SXM SX SVK SK SVN SI SLB SB SOM SO \
ZAF ZA SGS GS SSD SS ESP ES LKA LK SDN SD SUR SR SJM SJ SWE SE CHE CH SYR SY TWN TW TJK TJ TZA TZ THA TH TLS TL TGO TG TKL TK TON TO \
TTO TT TUN TN TUR TR TKM TM TCA TC TUV TV UGA UG UKR UA ARE AE GBR GB USA US UMI UM URY UY UZB UZ VUT VU VEN VE VNM VN VGB VG VIR VI \
WLF WF ESH EH YEM YE ZMB ZM ZWE ZW XKK XK XKX XK";

/// `gbr` → `GB`; unknown (Search Console's `zzz`) → empty.
pub fn alpha2(alpha3: &str) -> String {
    let want = alpha3.trim().to_ascii_uppercase();
    if want.len() == 2 {
        return want;
    }
    let mut it = PAIRS.split_ascii_whitespace();
    while let (Some(a3), Some(a2)) = (it.next(), it.next()) {
        if a3 == want {
            return a2.to_owned();
        }
    }
    String::new()
}

/// The language most of a country's people search in, where that is clear (not for countries
/// that search in several, like India, Switzerland or Canada).
pub fn language(country: &str) -> Option<&'static str> {
    const LANGS: &[(&str, &str)] = &[
        ("de", "DE AT LI"),
        ("fr", "FR MC SN CI CM ML BF NE TG BJ GA CG CD MG HT RE GP MQ GF NC PF"),
        ("es", "ES MX AR CO CL PE VE EC GT CU BO DO HN PY SV NI CR PA UY PR GQ"),
        ("pt", "BR PT AO MZ CV GW ST"),
        ("it", "IT SM VA"),
        ("nl", "NL SR AW CW"),
        ("pl", "PL"),
        ("ru", "RU BY KZ KG"),
        ("uk", "UA"),
        ("tr", "TR"),
        ("ja", "JP"),
        ("ko", "KR"),
        ("zh", "CN"),
        ("zh-tw", "TW HK MO"),
        ("vi", "VN"),
        ("th", "TH"),
        ("id", "ID"),
        ("ms", "MY BN"),
        ("ar", "SA AE EG MA DZ IQ JO KW QA OM BH LB TN LY SY YE SD PS MR"),
        ("he", "IL"),
        ("el", "GR CY"),
        ("cs", "CZ"),
        ("sk", "SK"),
        ("hu", "HU"),
        ("ro", "RO MD"),
        ("sv", "SE"),
        ("nb", "NO"),
        ("da", "DK"),
        ("fi", "FI"),
        ("bg", "BG"),
        ("hr", "HR"),
        ("sr", "RS"),
        ("sl", "SI"),
        ("lt", "LT"),
        ("lv", "LV"),
        ("et", "EE"),
        ("fa", "IR"),
        ("bn", "BD"),
        ("ka", "GE"),
        ("hy", "AM"),
        ("az", "AZ"),
        ("uz", "UZ"),
        ("en", "US GB AU NZ IE NG KE ZA GH JM TT UG ZM ZW"),
    ];
    LANGS.iter().find(|(_, list)| list.split(' ').any(|c| c == country)).map(|(l, _)| *l)
}

/// The site's own code for a language, if it has one: `zh-tw` also matches `zh-hant`, `nb` `no`.
pub fn site_code<'a>(lang: &str, site_langs: &'a [String]) -> Option<&'a str> {
    let same = |a: &str, b: &str| {
        let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
        a == b || matches!((a.as_str(), b.as_str()), ("zh-tw", "zh-hant") | ("zh-hant", "zh-tw") | ("nb", "no") | ("no", "nb") | ("zh", "zh-cn") | ("zh-cn", "zh"))
    };
    site_langs.iter().find(|l| same(l, lang)).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert_eq!(alpha2("deu"), "DE");
        assert_eq!(alpha2("usa"), "US");
        assert_eq!(alpha2("zzz"), "");
        assert_eq!(alpha2("xkk"), "XK");
        assert_eq!(PAIRS.split_ascii_whitespace().count() % 2, 0);
        assert_eq!(language("AT"), Some("de"));
        assert_eq!(language("IN"), None);
        let site = vec!["en".to_owned(), "zh-tw".to_owned(), "nb".to_owned()];
        assert_eq!(site_code("zh-tw", &site), Some("zh-tw"));
        assert_eq!(site_code("de", &site), None);
    }
}
