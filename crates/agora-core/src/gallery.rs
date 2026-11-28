//! The persona gallery: ready-made personas shipped with the app, one `personas/<name>/persona.md` each at the repo
//! root (see `personas/README.md`). Adding one copies it into the user's personas; from then on it is theirs to edit,
//! and the gallery entry stays as it is.

use std::sync::OnceLock;

use crate::avatar;
use crate::model::{LlmModel, Persona, PersonaDraft, VoiceRef};
use crate::prompts::unwrap_paragraphs;
use crate::store::{Result, Store};
use crate::tts::kokoro_speaker;

/// The gallery: (folder, persona.md, avatar.svg), in display order.
const GALLERY: [(&str, &str, &str); 14] = [
    ("ml-expert", include_str!("../../../personas/ml-expert/persona.md"), include_str!("../../../personas/ml-expert/avatar.svg")),
    ("mobile-developer", include_str!("../../../personas/mobile-developer/persona.md"), include_str!("../../../personas/mobile-developer/avatar.svg")),
    ("software-architect", include_str!("../../../personas/software-architect/persona.md"), include_str!("../../../personas/software-architect/avatar.svg")),
    ("therapist", include_str!("../../../personas/therapist/persona.md"), include_str!("../../../personas/therapist/avatar.svg")),
    ("product-manager", include_str!("../../../personas/product-manager/persona.md"), include_str!("../../../personas/product-manager/avatar.svg")),
    ("security-reviewer", include_str!("../../../personas/security-reviewer/persona.md"), include_str!("../../../personas/security-reviewer/avatar.svg")),
    ("language-tutor", include_str!("../../../personas/language-tutor/persona.md"), include_str!("../../../personas/language-tutor/avatar.svg")),
    ("devils-advocate", include_str!("../../../personas/devils-advocate/persona.md"), include_str!("../../../personas/devils-advocate/avatar.svg")),
    ("interviewer", include_str!("../../../personas/interviewer/persona.md"), include_str!("../../../personas/interviewer/avatar.svg")),
    ("writing-coach", include_str!("../../../personas/writing-coach/persona.md"), include_str!("../../../personas/writing-coach/avatar.svg")),
    ("startup-advisor", include_str!("../../../personas/startup-advisor/persona.md"), include_str!("../../../personas/startup-advisor/avatar.svg")),
    ("science-explainer", include_str!("../../../personas/science-explainer/persona.md"), include_str!("../../../personas/science-explainer/avatar.svg")),
    ("progressive", include_str!("../../../personas/progressive/persona.md"), include_str!("../../../personas/progressive/avatar.svg")),
    ("conservative", include_str!("../../../personas/conservative/persona.md"), include_str!("../../../personas/conservative/avatar.svg")),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryPersona {
    pub name: String,
    pub description: String,
    pub draft: PersonaDraft,
    /// The face (SVG), drawn by tools/draw-avatars.py.
    pub avatar_svg: &'static str,
}

/// Parses one `persona.md`: a `---` header of `key: value` lines, then the prompt. Anything missing, unknown or
/// unresolvable is an error naming `file` (caught by the tests, since the files are built in).
fn parse(file: &str, text: &str) -> std::result::Result<GalleryPersona, String> {
    let err = |m: String| format!("{file}: {m}");
    let rest = text.strip_prefix("---\n").ok_or_else(|| err("must start with a --- header".into()))?;
    let (header, prompt) = rest.split_once("\n---\n").ok_or_else(|| err("header has no closing ---".into()))?;
    let (mut name, mut description, mut voice, mut model, mut topic_words) = (None, None, None, None, None);
    for line in header.lines().filter(|l| !l.trim().is_empty()) {
        let (key, value) = line.split_once(':').ok_or_else(|| err(format!("not a key: value line: {line}")))?;
        let value = Some(value.trim().to_string());
        match key.trim() {
            "name" => name = value,
            "description" => description = value,
            "voice" => voice = value,
            "model" => model = value,
            "topic_words" => topic_words = value,
            other => return Err(err(format!("unknown key {other}"))),
        }
    }
    let need = |v: Option<String>, key: &str| v.filter(|v| !v.is_empty()).ok_or_else(|| err(format!("missing {key}")));
    let (name, description) = (need(name, "name")?, need(description, "description")?);
    let voice = need(voice, "voice")?;
    let speaker = kokoro_speaker(&voice).ok_or_else(|| err(format!("unknown voice {voice}")))?;
    let model = need(model, "model")?;
    let model = LlmModel::from_api_id(&model).ok_or_else(|| err(format!("unknown model {model}")))?;
    let system_prompt = unwrap_paragraphs(prompt);
    if system_prompt.is_empty() {
        return Err(err("empty prompt".into()));
    }
    Ok(GalleryPersona {
        draft: PersonaDraft {
            name: name.clone(),
            system_prompt,
            voice: VoiceRef { speaker, ..VoiceRef::default() },
            model,
            topic_words: topic_words.unwrap_or_default(),
        },
        name,
        description,
        avatar_svg: "",
    })
}

/// The built-in gallery, in display order.
pub fn gallery() -> &'static [GalleryPersona] {
    static LOADED: OnceLock<Vec<GalleryPersona>> = OnceLock::new();
    LOADED.get_or_init(|| {
        GALLERY
            .iter()
            .map(|(dir, text, svg)| GalleryPersona { avatar_svg: svg, ..parse(dir, text).expect("built-in persona gallery is valid") })
            .collect()
    })
}

impl GalleryPersona {
    /// Whether one of `personas` already came from this entry (same name, ignoring case).
    pub fn is_added(&self, personas: &[Persona]) -> bool {
        personas.iter().any(|p| p.name.trim().eq_ignore_ascii_case(&self.name))
    }

    /// The face as a PNG avatar.
    pub fn avatar(&self) -> Vec<u8> {
        static PNGS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
        let pngs = PNGS.get_or_init(|| gallery().iter().map(|g| avatar::from_svg(g.avatar_svg).expect("gallery face draws")).collect());
        let i = gallery().iter().position(|g| g.name == self.name).expect("a gallery entry");
        pngs[i].clone()
    }

    /// Copies this entry, with its face, into the user's personas.
    pub fn add_to(&self, store: &Store) -> Result<Persona> {
        let p = store.create_persona(&self.draft)?;
        store.set_avatar(p.id, Some(&self.avatar()))?;
        Ok(p)
    }
}

/// Once per database: gives personas without a picture the gallery face of the same name (personas added before
/// the gallery had faces, or written by hand with a gallery name). A picture removed later is not put back.
pub fn fill_missing_avatars(store: &Store) -> Result<()> {
    const DONE: &str = "gallery_avatars_filled";
    if store.setting(DONE)?.is_some() {
        return Ok(());
    }
    let with_picture = store.avatars()?;
    for p in store.personas()? {
        if with_picture.contains_key(&p.id) {
            continue;
        }
        if let Some(g) = gallery().iter().find(|g| g.name.eq_ignore_ascii_case(p.name.trim())) {
            store.set_avatar(p.id, Some(&g.avatar()))?;
        }
    }
    store.set_setting(DONE, "true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_gallery_is_complete_and_varied() {
        let g = gallery();
        assert_eq!(g.len(), 14);
        let mut names: Vec<_> = g.iter().map(|p| p.name.to_lowercase()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), g.len(), "names are unique");
        let mut voices: Vec<_> = g.iter().map(|p| p.draft.voice.speaker).collect();
        voices.sort();
        voices.dedup();
        assert_eq!(voices.len(), g.len(), "each persona has its own voice");
        for p in g {
            assert!(!p.description.is_empty() && p.description.len() < 80, "{}", p.name);
            assert!(!p.draft.topic_words.is_empty(), "{}", p.name);
            let prompt = &p.draft.system_prompt;
            assert!(prompt.len() > 200 && !prompt.contains("  "), "{}: {prompt}", p.name);
            assert!(!prompt.contains('\n') || prompt.contains("\n\n"), "{}: wrapped lines are joined", p.name);
            assert!(prompt.starts_with("You are"), "{}", p.name);
        }
    }

    #[test]
    fn persona_files_are_checked() {
        let file = |voice: &str, model: &str| {
            format!("---\nname: X\ndescription: d\nvoice: {voice}\nmodel: {model}\ntopic_words: w\n---\n\nYou are\nX.\n\nSecond.\n")
        };
        let ok = parse("x", &file("af_heart", "claude-sonnet-5-5")).unwrap();
        assert_eq!(ok.draft.system_prompt, "You are X.\n\nSecond.");
        assert!(parse("x", &file("zz_nobody", "claude-sonnet-5-5")).unwrap_err().contains("unknown voice"));
        assert!(parse("x", &file("af_heart", "gpt")).unwrap_err().contains("unknown model"));
        assert!(parse("x", "You are X.").unwrap_err().contains("--- header"));
        assert!(parse("x", "---\nname: X\ncolour: red\n---\nYou").unwrap_err().contains("unknown key colour"));
    }

    #[test]
    fn every_gallery_folder_is_listed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../personas");
        let mut folders: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect();
        folders.sort();
        let mut listed: Vec<String> = GALLERY.iter().map(|(d, _, _)| d.to_string()).collect();
        listed.sort();
        assert_eq!(folders, listed);
    }

    #[test]
    fn every_face_draws() {
        for g in gallery() {
            let png = g.avatar();
            assert!(png.starts_with(b"\x89PNG") && png.len() > 2000, "{}", g.name);
        }
    }

    #[test]
    fn missing_faces_are_filled_once_by_name() {
        let store = Store::in_memory(|| -14_182_940_000).unwrap();
        let mine = store.create_persona(&PersonaDraft { name: "software ARCHITECT".into(), ..Default::default() }).unwrap();
        let other = store.create_persona(&PersonaDraft { name: "My cat".into(), ..Default::default() }).unwrap();
        fill_missing_avatars(&store).unwrap();
        assert!(store.avatar(mine.id).unwrap().is_some());
        assert!(store.avatar(other.id).unwrap().is_none());
        store.set_avatar(mine.id, None).unwrap(); // I removed it on purpose
        fill_missing_avatars(&store).unwrap();
        assert!(store.avatar(mine.id).unwrap().is_none(), "not put back");
    }

    #[test]
    fn adding_copies_into_my_personas_once_marked_added() {
        let store = Store::in_memory(|| -141_000_000_000).unwrap(); // 20 July 1969
        let ml = &gallery()[0];
        assert!(!ml.is_added(&store.personas().unwrap()));
        let p = ml.add_to(&store).unwrap();
        assert_eq!((p.name.as_str(), p.voice.speaker), (ml.name.as_str(), ml.draft.voice.speaker));
        assert_eq!(p.system_prompt, ml.draft.system_prompt);
        assert_eq!(store.avatar(p.id).unwrap(), Some(ml.avatar()), "with its face");
        assert!(ml.is_added(&store.personas().unwrap()));
        assert!(!gallery()[1].is_added(&store.personas().unwrap()));
    }
}
