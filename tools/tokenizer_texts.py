"""Write tests/llm/tokenizer/texts.json: the texts that tokenizers are compared on (tools/llm_test.py).

They are made from the small collections below with a fixed seed, so the file can be made again.
The characters 1 and 2 do not occur: the test programs use them between fields and records.

Usage: python tools/tokenizer_texts.py
"""
# ruff: noqa: E501

from __future__ import annotations

import json
import random
import unicodedata
from collections.abc import Callable
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "tests" / "llm" / "tokenizer" / "texts.json"
COUNT = 5000

ENGLISH = """The quick brown fox jumps over the lazy dog, doesn't it? I'll say we've seen that before; they'd agree.
"Hello," she said. "It's 7:45 p.m. already!" Don't panic -- the train won't leave until 8. You're right, I'm late.
A small model on an old laptop can still be useful. Read the file, check every number, then write the answer down.
In 1969, two people walked on the Moon (Apollo 11). The price rose from $1,299.99 to $2,000,000 within 12 months.
WE'VE GOT THIS! He'LL do it, she'D rather not. rock'n'roll, the '90s, O'Brien's, y'all'd've
e-mail: someone@example.com, https://example.com/a/b?c=d&e=f#top state-of-the-art, i.e. 3.14159 and 6.022e23"""
CODE = [
    "def add(a: int, b: int) -> int:\n    return a + b\n",
    "for (int i = 0; i < n; ++i) {\n\tsum += a[i] * b[i];\n}\r\n",
    'if x != None and y >= 10:\n        print(f"{x!r}: {y:>8.3f}")\n    else:\n        pass\n',
    "SELECT name, COUNT(*) FROM users WHERE age > 21 GROUP BY name;\n",
    '<div class="box"><p>Hi &amp; bye</p></div>\n\n\n<!-- end -->',
    'fn main() {\n    let v: Vec<u8> = vec![0; 1024];\n    println!("{:?}", &v[..4]);\n}\n',
    "git commit -m 'fix: a_b_c' && ls -la | grep \"x\" > /dev/null 2>&1",
    '{"a": [1, 2.5e-3, null, true], "b": {"c": "\\u00e9\\n"}}',
    "0x1F600 0b1010 1_000_000 #include <stdio.h>\n#define MAX(a,b) ((a)>(b)?(a):(b))\n",
    "model Net:\n    w: Tensor[f32, 4, 4]\n\n    def forward(self, x):\n        return x @ self.w\n",
]
LANGUAGES = {
    "hindi": "नमस्ते दुनिया। आप कैसे हैं? मैं ठीक हूँ, धन्यवाद! यह एक छोटा वाक्य है। क़लम ज़रूरी है, १२३४ रुपये। "
    "भारत में बहुत सी भाषाएँ बोली जाती हैं। श्री कृष्ण ने कहा॥",
    "tamil": "வணக்கம் உலகம்! நீங்கள் எப்படி இருக்கிறீர்கள்? நான் நன்றாக இருக்கிறேன், நன்றி. தமிழ் ஒரு பழமையான மொழி. "
    "கோயம்புத்தூர், சென்னை, மதுரை. ௧௨௩ கொடுக்கப்பட்டது.",
    "chinese": "你好，世界！今天天气很好。我们在学习编程语言和编译器。价格是１２３元，约合45美元。"
    "“小模型”也能在旧电脑上运行吗？繁體中文：機器學習、資料與網路。𠮷野家",
    "japanese": "こんにちは、世界！プログラミングは楽しいです。東京タワーは333メートルです。ガギグゲゴ、ｶﾞｷﾞ",
    "korean": "안녕하세요 세계! 저는 작은 언어 모델입니다. 오늘은 2026년 12월 24일입니다. 각낳닭",
    "russian": "Привет, мир! Как дела? Это — короткое предложение № 5. Ёлка, йод и съезд.",
    "arabic": "مرحبا بالعالم! كيف حالك؟ هذا نَصٌّ قصير، والرقم هو ١٢٣٤.",
    "thai": "สวัสดีชาวโลก วันนี้อากาศดีมาก ราคา ๑๒๓ บาท",
    "vietnamese": "Xin chào thế giới! Tiếng Việt có nhiều dấu: ấ ầ ẩ ẫ ậ, ớ ờ ở ỡ ợ.",
    "european": "Žluťoučký kůň; Straße, Größe, façade, naïve, coração, İstanbul, ıspanak, Ångström, œuvre, ¿qué?",
    "greek": "Καλημέρα κόσμε! Τι κάνεις; Ο άνθρωπος, ᾠδή, Ὀδυσσεύς.",
    "hebrew": "שלום עולם! מה שלומך? שָׁלוֹם 123",
}
EMOJI = "😀 😂 🤖 🚀 👍🏽 👩‍💻 👨‍👩‍👧‍👦 🇮🇳 🇩🇪 ❤️ ✨ 🏳️‍🌈 1️⃣ ☕ ♥ 🫠".split(" ")
SYMBOLS = "€ £ ¥ © ® ™ ° ± × ÷ ≤ ≠ ∑ √ ∞ ∂ → ⇒ ½ ² ³ Ⅳ ① № • … — – “ ” ‘ ’ « » § ¶ † ￥ 𝛼 𝟙 ﷽ ﬁ ㎏ �".split(
    " "
)
BLANKS = [
    " ",
    "  ",
    "\t",
    "\n",
    "\r\n",
    "\r",
    "\n\n",
    " ",
    "　",
    " ",
    " ",
    "\x0b",
    "\x0c",
    "\x85",
    "​",
    "﻿",
]
CONTROLS = [
    "<|im_start|>", "<|im_end|>", "<|endoftext|>", "<|begin_of_text|>", "<|eot_id|>", "<|start_header_id|>",
    "<|end_header_id|>", "<|reserved_special_token_1|>", "<|reserved_special_token_100|>", "<tool_call>", "</tool_call>",
    "<|fim_prefix|>", "<file_sep>", "<filename>", "<jupyter_code>", "<repo_name>", "<|im_end|", "<|", "|>", "<|im_start|", "<|IM_END|>",
]  # fmt: skip
SHORT = [
    "'s",
    "'t",
    "'re",
    "'ve",
    "'m",
    "'ll",
    "'d",
    "'S",
    "'T",
    "'RE",
    "'Ve",
    "'M",
    "'lL",
    "'D",
    "'ſ",
    "'x",
    "'l",
    "'r",
    "''s",
    "’s",
]


def main() -> None:
    rng = random.Random(20261224)
    words = {name: text.split(" ") for name, text in LANGUAGES.items()}
    english = ENGLISH.split(" ")

    def some(pool: list[str], low: int, high: int, sep: str = " ") -> str:
        at = rng.randrange(len(pool))
        return sep.join(pool[(at + i) % len(pool)] for i in range(rng.randint(low, high)))

    def language() -> str:
        name = rng.choice(list(words))
        text = some(words[name], 1, 8)
        a = rng.randrange(len(text)) if rng.random() < 0.3 else 0
        return text[a:]  # can start in the middle of a word, with a mark

    def character() -> str:
        while True:
            c = rng.choice(
                (rng.randrange(3, 0x250), rng.randrange(0x250, 0x3100), rng.randrange(3, 0x20000))
            )
            if not 0xD800 <= c < 0xE000:
                return chr(c)

    def number() -> str:
        digits = rng.choice(
            ("0123456789",) * 6 + ("०१२३४५६७८९", "٠١٢٣٤٥٦٧٨٩", "０１２３４５６７８９", "²³¹½Ⅷ㊿")
        )
        text = "".join(rng.choice(digits) for _ in range(rng.randint(1, 12)))
        return (
            rng.choice(("", " ", "-", "$", "v"))
            + text
            + rng.choice(("", "%", "px", " ", ".5", ",000"))
        )

    def marks() -> str:
        """Letters with marks in any order: only one side of them is in normal form."""
        base = "aeouAEn가ᄀक்कשبκぅ"
        accents = "̸़゙्ְَّ̧̨̣̀́̂̃̈ͅᅡᆨ̴᷺"
        return "".join(
            rng.choice(base)
            + "".join(rng.choice(accents) for _ in range(rng.choice((0, 1, 1, 2, 3, 6))))
            for _ in range(rng.randint(1, 6))
        )

    def decomposed() -> str:
        return unicodedata.normalize(rng.choice(("NFD", "NFKD")), language())

    def blanks() -> str:
        return "".join(
            rng.choice(BLANKS) * rng.choice((1, 1, 2, 3, 3, 17)) for _ in range(rng.randint(1, 4))
        )

    def punctuation() -> str:
        return "".join(
            rng.choice("!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~") for _ in range(rng.randint(1, 9))
        )

    def repeated() -> str:
        return rng.choice(
            ("a", "ab", "=", "-", " ", "\n", "7", "ह", "哈", "😀", ".", "xyz ")
        ) * rng.randint(2, 100)

    pieces: list[tuple[int, Callable[[], str]]] = [
        (9, lambda: some(english, 1, 8)),
        (5, lambda: rng.choice(CODE)),
        (9, language),
        (3, lambda: some(words["hindi"], 1, 6)),
        (3, lambda: some(words["tamil"], 1, 6)),
        (3, lambda: some(words["chinese"], 1, 2)),
        (4, lambda: some(EMOJI, 1, 4, rng.choice(("", " ")))),
        (2, lambda: rng.choice(SYMBOLS)),
        (5, blanks),
        (4, lambda: rng.choice(CONTROLS)),
        (3, lambda: rng.choice(english) + rng.choice(SHORT) + rng.choice(("", " ", "x", "1", "é"))),
        (4, number),
        (3, marks),
        (3, decomposed),
        (3, lambda: "".join(character() for _ in range(rng.randint(1, 8)))),
        (3, punctuation),
        (1, repeated),
    ]
    weights = [w for w, _ in pieces]
    texts = [
        "",
        " ",
        "\n",
        "a",
        " a",
        "a ",
        "  a",
        "\r\n",
        "\r\na",
        " \n a",
        "\n\n\n",
        "'s",
        " 's",
        "\0",
    ]
    seen = set(texts)
    while len(texts) < COUNT:
        many = rng.choice((1, 1, 1, 1, 2, 2, 2, 3, 5))
        chosen = rng.choices(pieces, weights, k=many)
        text = "".join(make() + rng.choice(("", "", " ", "\n")) for _, make in chosen)
        if text not in seen:
            seen.add(text)
            texts.append(text)
    assert not any(c in text for text in texts for c in "\1\2")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    lines = ",\n".join(json.dumps(text, ensure_ascii=False) for text in texts)
    OUT.write_text(f"[\n{lines}\n]\n", encoding="utf-8", newline="\n")
    size = OUT.stat().st_size / 1000
    print(f"{OUT.name}: {len(texts)} texts, {sum(map(len, texts))} characters, {size:.0f} KB")


if __name__ == "__main__":
    main()
