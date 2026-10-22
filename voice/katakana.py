"""English lesson text -> katakana, so the Japanese-only character models can read it (as Japanese-accented English)."""
from __future__ import annotations

import re
from functools import lru_cache

import e2k
import inflect

_c2k = e2k.C2K()
_num = inflect.engine()
_PUNCT = {",": "、", ".": "。", "!": "！", "?": "？", ";": "、", ":": "、", "(": "、", ")": "、", "-": "ー"}
_LETTERS = dict(zip("abcdefghijklmnopqrstuvwxyz", "エー ビー シー ディー イー エフ ジー エイチ アイ ジェー ケー エル エム エヌ オー ピー キュー アール エス ティー ユー ブイ ダブリュー エックス ワイ ゼット".split()))


@lru_cache(maxsize=20000)
def _word(w: str) -> str:
    if len(w) <= 4 and w.isupper():  # acronyms: CPU, OS, PCB -> spelled out
        return "".join(_LETTERS[c] for c in w.lower())
    if w in ("a", "A"):  # the article, not the letter
        return "ア"
    if len(w) == 1:
        return _LETTERS.get(w.lower(), "")
    return _c2k(w.lower())


def to_katakana(text: str) -> str:
    text = re.sub(r"\d+(?:\.\d+)?", lambda m: " " + _num.number_to_words(m.group()) + " ", text)
    out: list[str] = []
    for tok in re.findall(r"[A-Za-z]+(?:'[a-z]+)?|[,.!?;:()\-]|[^\sA-Za-z]+", text):
        if tok[0].isalpha():
            out.append(_word(tok.replace("'", "")))
        elif tok in _PUNCT:
            out.append(_PUNCT[tok])
        elif re.search(r"[぀-ヿ一-鿿]", tok):  # already Japanese
            out.append(tok)
    s = "".join(out).strip("、")
    return s if s.endswith(("。", "！", "？")) else s + "。"
