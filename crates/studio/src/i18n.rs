use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::Path,
};
pub use xlocale::{Language, current};

pub fn use_machine_language() {
    xlocale::set(Language::It);
}

const FILE: &str = "language.txt";

fn load(dir: &Path) -> anyhow::Result<Language> {
    let file = match fs::File::open(dir.join(FILE)) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Language::It),
        Err(e) => return Err(e.into()),
    };
    let mut value = String::new();
    let count = file.take(32).read_to_string(&mut value)?;
    let code = value.trim_start_matches('\u{feff}').trim();
    Language::ALL
        .into_iter()
        .find(|lang| count < 32 && lang.code() == code)
        .ok_or_else(|| anyhow::anyhow!("language.txt: it, en, es, fr, zh, ja"))
}

pub fn init() -> anyhow::Result<()> {
    let lang = load(&crate::data_directory()?)?;
    xlocale::set(lang);
    Ok(())
}

fn save(dir: &Path, lang: Language) -> anyhow::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(lang.code().as_bytes())?;
    file.persist(dir.join(FILE))?;
    Ok(())
}

pub fn select(lang: Language) -> anyhow::Result<()> {
    save(&crate::get_data_path()?, lang)?;
    xlocale::set(lang);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_preference_round_trips_and_accepts_setup_encoding() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert_eq!(load(dir).unwrap(), Language::It);
        for lang in Language::ALL {
            save(dir, lang).unwrap();
            assert_eq!(load(dir).unwrap(), lang);
        }
        fs::write(dir.join(FILE), "\u{feff}zh\r\n").unwrap();
        assert_eq!(load(dir).unwrap(), Language::Zh);
        fs::write(dir.join(FILE), "??").unwrap();
        assert!(load(dir).is_err());
    }
}
