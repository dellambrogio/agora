#!/usr/bin/env python3
"""Draws the gallery personas' avatars: flat character faces, one SVG per persona (personas/<name>/avatar.svg).

Each face is a few traits (skin, hair style and colour, eyes, brows, mouth, extras, clothes, background), so the
set stays consistent; change a trait here and run `python3 tools/draw-avatars.py` again.
"""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "personas"

# name -> traits. Faces match the persona's voice (American/British, female/male).
FACES = {
    "ml-expert": dict(skin="#F1C27D", hair="long", hair_color="#2B1B12", bg="#5B8DEF", clothes="#2E3A59",
                      extras=["glasses"], mouth="smile"),
    "mobile-developer": dict(skin="#E0AC69", hair="curly", hair_color="#3B2417", bg="#F28C38", clothes="#3D3D3D",
                             extras=["hoodie"], mouth="grin"),
    "software-architect": dict(skin="#F5D0B0", hair="side", hair_color="#9E9E9E", bg="#4C6A92", clothes="#5D4037",
                               extras=["glasses", "beard_grey"], mouth="smile"),
    "therapist": dict(skin="#C68642", hair="bun", hair_color="#1C1C1C", bg="#E57C9A", clothes="#F3E5D8",
                      extras=["earrings"], mouth="soft"),
    "product-manager": dict(skin="#FFDBAC", hair="bob", hair_color="#C8963E", bg="#26A69A", clothes="#37474F",
                            extras=["collar"], mouth="smile"),
    "security-reviewer": dict(skin="#8D5524", hair="buzz", hair_color="#1A1A1A", bg="#455A64", clothes="#212121",
                              extras=["stubble"], mouth="flat"),
    "language-tutor": dict(skin="#FCE0CC", hair="ponytail", hair_color="#B5471B", bg="#7E57C2", clothes="#F9A825",
                           extras=["scarf", "freckles"], mouth="grin"),
    "devils-advocate": dict(skin="#E8B98A", hair="spiky", hair_color="#4A2C1A", bg="#C62828", clothes="#263238",
                            extras=["goatee", "raised_brow"], mouth="smirk"),
    "interviewer": dict(skin="#D9A066", hair="side", hair_color="#2F2016", bg="#546E7A", clothes="#263238",
                        extras=["tie"], mouth="flat"),
    "writing-coach": dict(skin="#F3CFB3", hair="wavy", hair_color="#6D4C41", bg="#8D6E63", clothes="#EFEBE9",
                          extras=["glasses_round"], mouth="soft"),
    "startup-advisor": dict(skin="#B07A4F", hair="bald", hair_color="#2A1A10", bg="#FFB300", clothes="#1565C0",
                            extras=["beard"], mouth="grin"),
    "science-explainer": dict(skin="#F6D5BE", hair="wild", hair_color="#ECEFF1", bg="#00897B", clothes="#FAFAFA",
                              extras=["lab_coat"], mouth="grin"),
    "progressive": dict(skin="#A0673C", hair="afro", hair_color="#1B1B1B", bg="#43A047", clothes="#6A1B9A",
                        extras=["earrings"], mouth="smile"),
    "conservative": dict(skin="#F2C9A5", hair="neat", hair_color="#5D4037", bg="#1E3A5F", clothes="#1A237E",
                         extras=["collar", "tie_red"], mouth="smile"),
}


def darker(hex_color, f=0.82):
    r, g, b = (int(hex_color[i:i + 2], 16) for i in (1, 3, 5))
    return "#%02X%02X%02X" % (int(r * f), int(g * f), int(b * f))


def hair_back(style, c):
    shapes = {
        "long": f'<path d="M72 112 C70 58 100 44 128 44 C156 44 186 58 184 112 L190 206 L66 206 Z" fill="{c}"/>',
        "wavy": f'<path d="M70 110 C68 56 100 42 128 42 C156 42 188 56 186 110 C194 140 180 160 192 188 C176 206 '
                f'150 200 128 204 C106 200 80 206 64 188 C76 160 62 140 70 110 Z" fill="{c}"/>',
        "bob": f'<path d="M72 106 C72 60 100 46 128 46 C156 46 184 60 184 106 L186 156 C170 164 150 160 128 160 '
               f'C106 160 86 164 70 156 Z" fill="{c}"/>',
        "ponytail": f'<path d="M168 70 C200 80 204 130 194 176 C188 150 182 120 170 100 Z" fill="{c}"/>',
        "afro": f'<circle cx="128" cy="92" r="72" fill="{c}"/>',
        "wild": f'<circle cx="80" cy="96" r="24" fill="{c}"/><circle cx="176" cy="96" r="24" fill="{c}"/>'
                f'<circle cx="100" cy="64" r="24" fill="{c}"/><circle cx="156" cy="64" r="24" fill="{c}"/>'
                f'<circle cx="128" cy="54" r="24" fill="{c}"/>',
        "bun": f'<circle cx="128" cy="44" r="20" fill="{c}"/>',
    }
    return shapes.get(style, "")


def hair_front(style, c):
    shapes = {
        "long": f'<path d="M82 108 C82 68 104 54 128 54 C152 54 176 66 176 106 C166 84 148 74 132 76 '
                f'C116 82 96 88 82 108 Z" fill="{c}"/>',
        "wavy": f'<path d="M80 110 C80 66 104 52 128 52 C154 52 178 66 178 108 C168 86 150 78 136 80 '
                f'C120 86 98 92 80 110 Z" fill="{c}"/>',
        "bob": f'<path d="M80 104 C80 66 104 54 128 54 C152 54 176 66 176 104 L176 96 C160 86 96 86 80 96 Z" '
               f'fill="{c}"/>',
        "ponytail": f'<path d="M82 104 C82 64 104 52 128 52 C154 52 176 64 176 104 C164 80 146 72 128 72 '
                    f'C110 72 92 80 82 104 Z" fill="{c}"/>',
        "bun": f'<path d="M82 106 C82 66 104 56 128 56 C152 56 174 66 174 106 C164 82 146 74 128 74 '
               f'C110 74 92 82 82 106 Z" fill="{c}"/>',
        "curly": "".join(f'<circle cx="{x}" cy="{y}" r="15" fill="{c}"/>' for x, y in
                         [(88, 86), (102, 68), (120, 60), (138, 60), (156, 68), (170, 86), (95, 80), (162, 80),
                          (128, 70), (112, 72), (146, 72)]),
        "side": f'<path d="M80 104 C78 66 104 52 130 52 C158 52 180 68 176 102 C170 86 158 78 140 76 '
                f'C120 76 104 72 96 66 C90 76 84 88 80 104 Z" fill="{c}"/>',
        "neat": f'<path d="M80 102 C78 64 104 52 128 52 C156 52 180 66 176 100 C172 84 160 76 146 74 '
                f'L108 74 C96 78 86 88 80 102 Z" fill="{c}"/><path d="M108 74 L118 56" stroke="{darker(c, 0.7)}" '
                f'stroke-width="3"/>',
        "buzz": f'<path d="M82 100 C82 64 104 54 128 54 C152 54 174 64 174 100 C160 80 96 80 82 100 Z" '
                f'fill="{c}" opacity="0.85"/>',
        "spiky": f'<path d="M80 102 L84 70 L96 80 L100 52 L114 70 L124 44 L134 68 L148 48 L154 74 L168 60 '
                 f'L170 84 L178 80 L176 102 C160 84 96 84 80 102 Z" fill="{c}"/>',
        "afro": "",
        "wild": "",
        "bald": f'<path d="M80 112 C80 100 82 94 86 90 L88 112 Z M176 112 C176 100 174 94 170 90 L168 112 Z" '
                f'fill="{c}"/>',
    }
    return shapes[style]


def mouth(kind):
    m = {
        "smile": '<path d="M114 142 Q128 154 142 142" stroke="#5A2E1A" stroke-width="4" fill="none" '
                 'stroke-linecap="round"/>',
        "grin": '<path d="M112 140 Q128 160 144 140 Z" fill="#7A2E1E"/><path d="M116 141 L140 141 L138 145 '
                'L118 145 Z" fill="#FFFFFF"/>',
        "soft": '<path d="M118 144 Q128 150 138 144" stroke="#8A3B2A" stroke-width="4" fill="none" '
                'stroke-linecap="round"/>',
        "flat": '<path d="M116 145 L140 145" stroke="#5A2E1A" stroke-width="4" stroke-linecap="round"/>',
        "smirk": '<path d="M114 146 Q132 148 144 138" stroke="#5A2E1A" stroke-width="4" fill="none" '
                 'stroke-linecap="round"/>',
    }
    return m[kind]


def face(t):
    skin, hc, clothes = t["skin"], t["hair_color"], t["clothes"]
    ex = set(t["extras"])
    parts = []
    parts.append(f'<rect width="256" height="256" fill="{t["bg"]}"/>')
    parts.append(hair_back(t["hair"], hc))
    # Body and neck.
    body = clothes
    parts.append(f'<path d="M40 256 C40 200 84 178 128 178 C172 178 216 200 216 256 Z" fill="{body}"/>')
    if "lab_coat" in ex:
        parts.append('<path d="M128 182 L108 256 L100 256 L96 190 Z M128 182 L148 256 L156 256 L160 190 Z" '
                     'fill="#CFD8DC"/><path d="M118 180 L128 200 L138 180 Z" fill="#90CAF9"/>')
    if "hoodie" in ex:
        parts.append(f'<path d="M84 186 C96 210 160 210 172 186 C160 196 96 196 84 186 Z" fill="{darker(body)}"/>'
                     '<path d="M118 200 L116 226 M138 200 L140 226" stroke="#BDBDBD" stroke-width="3"/>')
    parts.append(f'<rect x="113" y="148" width="30" height="38" rx="10" fill="{darker(skin, 0.9)}"/>')
    if "collar" in ex:
        parts.append('<path d="M106 182 L128 202 L118 214 Z M150 182 L128 202 L138 214 Z" fill="#FFFFFF"/>')
    if "tie" in ex or "tie_red" in ex:
        color = "#B71C1C" if "tie_red" in ex else "#90A4AE"
        if "collar" not in ex:
            parts.append('<path d="M108 182 L128 200 L120 212 Z M148 182 L128 200 L136 212 Z" fill="#ECEFF1"/>')
        parts.append(f'<path d="M122 200 L134 200 L138 214 L128 252 L118 214 Z" fill="{color}"/>')
    if "scarf" in ex:
        parts.append('<path d="M98 178 C110 194 146 194 158 178 L162 196 C146 210 110 210 94 196 Z" '
                     'fill="#00897B"/><path d="M140 198 L150 236 L136 236 L132 200 Z" fill="#00796B"/>')
    # Head.
    parts.append(f'<circle cx="82" cy="118" r="11" fill="{skin}"/><circle cx="174" cy="118" r="11" fill="{skin}"/>')
    if "earrings" in ex:
        parts.append('<circle cx="80" cy="132" r="4" fill="#FFD54F"/><circle cx="176" cy="132" r="4" '
                     'fill="#FFD54F"/>')
    parts.append(f'<ellipse cx="128" cy="112" rx="47" ry="55" fill="{skin}"/>')
    if "stubble" in ex:
        parts.append(f'<path d="M86 128 C90 170 166 170 170 128 C160 160 96 160 86 128 Z" '
                     f'fill="{hc}" opacity="0.25"/>')
    if "beard" in ex or "beard_grey" in ex:
        bc = "#BDBDBD" if "beard_grey" in ex else hc
        parts.append(f'<path d="M84 122 C86 178 170 178 172 122 C166 140 156 146 146 150 C136 140 120 140 110 150 '
                     f'C100 146 90 140 84 122 Z" fill="{bc}"/>')
    if "goatee" in ex:
        parts.append(f'<path d="M116 156 C118 170 138 170 140 156 C134 160 122 160 116 156 Z" fill="{hc}"/>')
    parts.append(hair_front(t["hair"], hc))
    # Eyes and brows.
    parts.append('<circle cx="110" cy="116" r="5.5" fill="#2B1B12"/><circle cx="146" cy="116" r="5.5" '
                 'fill="#2B1B12"/><circle cx="112" cy="114" r="1.8" fill="#FFFFFF"/>'
                 '<circle cx="148" cy="114" r="1.8" fill="#FFFFFF"/>')
    brow = darker(hc, 0.8) if t["hair"] not in ("wild",) else "#9E9E9E"
    left = "M100 102 Q110 96 120 101"
    right = "M136 96 Q146 90 156 97" if "raised_brow" in ex else "M136 101 Q146 96 156 102"
    parts.append(f'<path d="{left} M{right[1:]}" stroke="{brow}" stroke-width="4" fill="none" '
                 'stroke-linecap="round"/>')
    if "freckles" in ex:
        parts.append("".join(f'<circle cx="{x}" cy="{y}" r="1.6" fill="#C0703A"/>' for x, y in
                             [(100, 130), (106, 134), (96, 135), (156, 130), (150, 134), (160, 135)]))
    parts.append(f'<path d="M128 118 Q124 132 130 134" stroke="{darker(skin, 0.75)}" stroke-width="3" '
                 'fill="none" stroke-linecap="round"/>')
    parts.append(mouth(t["mouth"]))
    if "glasses" in ex:
        parts.append('<g stroke="#263238" stroke-width="3.5" fill="none"><rect x="94" y="104" width="32" '
                     'height="24" rx="6"/><rect x="130" y="104" width="32" height="24" rx="6"/>'
                     '<path d="M126 114 L130 114"/></g>')
    if "glasses_round" in ex:
        parts.append('<g stroke="#8D6E63" stroke-width="3.5" fill="none"><circle cx="110" cy="116" r="14"/>'
                     '<circle cx="146" cy="116" r="14"/><path d="M124 114 L132 114"/></g>')
    body_svg = "\n  ".join(p for p in parts if p)
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">\n'
        '  <!-- Drawn by tools/draw-avatars.py -->\n'
        '  <defs><clipPath id="c"><circle cx="128" cy="128" r="128"/></clipPath></defs>\n'
        f'  <g clip-path="url(#c)">\n  {body_svg}\n  </g>\n</svg>\n'
    )


for name, traits in FACES.items():
    (ROOT / name / "avatar.svg").write_text(face(traits))
    print(f"personas/{name}/avatar.svg")
