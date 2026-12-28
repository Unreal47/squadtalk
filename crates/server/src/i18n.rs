use std::collections::HashMap;
use std::path::Path;

const PL_JSON: &str = include_str!("../locales/pl.json");
const EN_JSON: &str = include_str!("../locales/en.json");

#[derive(Clone)]
pub struct Translator {
    map: HashMap<String, String>,
    fallback: HashMap<String, String>,
}

impl Translator {
    /// Wczytuje język: najpierw szuka `locales/<lang>.json` na dysku, potem wbudowanego.
    pub fn load(lang: &str, data_dir: Option<&Path>) -> Self {
        let fallback: HashMap<String, String> =
            serde_json::from_str(EN_JSON).unwrap_or_default();

        let disk_map = data_dir
            .map(|d| d.join("locales").join(format!("{lang}.json")))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<HashMap<String, String>>(&s).ok());

        let map = disk_map.unwrap_or_else(|| match lang {
            "pl" => serde_json::from_str(PL_JSON).unwrap_or_default(),
            "en" => fallback.clone(),
            _ => fallback.clone(),
        });

        Self { map, fallback }
    }

    pub fn t(&self, key: &str) -> String {
        self.map
            .get(key)
            .or_else(|| self.fallback.get(key))
            .cloned()
            .unwrap_or_else(|| key.to_string())
    }

    pub fn tf(&self, key: &str, vars: &[(&str, &str)]) -> String {
        let mut s = self.t(key);
        for (k, v) in vars {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }
}