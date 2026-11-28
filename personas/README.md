# Personas

The prompts the app gives Claude.

- `app.md`: added to every persona's prompt, including the ones users write themselves: how to behave in a spoken
  conversation.
- `<name>/persona.md`: the persona gallery, ready-made personas the app offers to add (Calls drawer → gallery
  button). Adding one copies it into the user's personas, so editing a file here never changes a persona someone
  already added.

Each persona is a folder with a `persona.md` (a header between `---` lines, then the system prompt) and an
`avatar.svg`: its face, drawn by `tools/draw-avatars.py` from a few traits (skin, hair, glasses, clothes…); edit the
traits there and run it again. The app turns the face into a PNG when the persona is added.

```
---
name: ML expert                 shown in the app; how the user addresses it in a group call
description: One line.          shown in the gallery (under 80 characters)
voice: af_bella                 Kokoro English voice id: af_/am_ American, bf_/bm_ British; f female, m male
model: claude-sonnet-5-5        Claude model id
topic_words: PyTorch, LoRA      comma-separated words that help speech recognition
---

You are ...                     the prompt: who the persona is and how it helps
```

- Start the prompt with "You are ...": its first sentence is how the other personas see this one in a group call.
- Lines are joined; a blank line starts a new paragraph.
- Don't repeat how to talk on a voice call: the app adds `app.md` to every persona's prompt.
- To add a persona: create the folder, add its face to `tools/draw-avatars.py`, and list it in `GALLERY` in
  `crates/agora-core/src/gallery.rs` (that sets the order). Each
  persona needs its own voice; `cargo test -p agora-core gallery` checks the files.
