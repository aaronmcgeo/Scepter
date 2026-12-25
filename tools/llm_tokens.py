"""Tests of the tokenizer (stdlib/orb/text/) against `tokenizers`; run by llm_test.py."""

from __future__ import annotations

import json
import random
import re
import statistics
import time
from collections import Counter
from collections.abc import Callable, Iterable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import gguf
from gguf import GGUFReader
from llm_common import MODELS, ROOT, check, run
from tokenizers import Regex, Tokenizer, decoders, models, normalizers, pre_tokenizers, trainers

TEXTS = ROOT / "tests" / "llm" / "tokenizer" / "texts.json"
SHORT = r"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|"
REST = r"| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"
RULES = {
    "smollm": "",
    "llama-bpe": SHORT + r"\p{N}{1,3}" + REST,
    "qwen2": SHORT + r"\p{N}" + REST,
    "gpt-2": "",
    "pieces": "",
}
CONTROLS = ["<|begin|>", "<|im_start|>", "<|im_end|>", "<|im_end|>>"]
# One word, one run of blanks, marks in the wrong order ...: nothing may take quadratic time.
LONG = ["a", "ab", " ", "\n ", "\u0301\u0323", "=", "7"]
LONG = [x * (100000 // len(x)) for x in LONG]
OTHERS = ["<tool_call>", "é<é"]  # added, but no control tokens


def texts() -> list[str]:
    return json.loads(TEXTS.read_text(encoding="utf-8"))


def reference(path: Path, gguf_file: Path | None) -> Tokenizer:
    """The tokenizer of a tokenizer.json. A GGUF file can call other tokens control tokens."""
    if gguf_file is None:
        return Tokenizer.from_file(str(path))
    j = json.loads(path.read_text(encoding="utf-8"))
    kinds = GGUFReader(gguf_file).fields["tokenizer.ggml.token_type"].contents()
    for a in j["added_tokens"]:
        a["special"] = kinds[a["id"]] == 3
    return Tokenizer.from_str(json.dumps(j))


def compare(exe: Path, path: Path, ref: Tokenizer, cases: list[str], tmp: Path, name: str) -> str:
    """Every token of every text, decoding, and decoding token by token."""
    (tmp / "in.txt").write_bytes("\2".join(cases).encode())
    said = run(exe, path, "cases", tmp / "in.txt", tmp / "out.txt")
    if said:
        check(False, f"{name}: {said[:200]}")
        return "failed"
    first, *found = (tmp / "out.txt").read_bytes().decode().split("\2")
    check(len(found) == len(cases), f"{name}: {len(found)} answers for {len(cases)} texts")
    want = [e.ids for e in ref.encode_batch(cases, add_special_tokens=False)]
    ref.encode_special_tokens = True
    plain = [e.ids for e in ref.encode_batch(cases, add_special_tokens=False)]
    ref.encode_special_tokens = False
    prompt = ref.encode("x").ids
    _, bos, _, add_bos, _ = first.split(" ")
    ours = ([int(bos)] if add_bos == "True" else []) + ref.encode("x", add_special_tokens=False).ids
    check(prompt == ours, f"{name}: a prompt starts with {prompt}, not {ours}")
    # In normal form for Qwen2. A byte without a token is lost (SmolLM2), here and there.
    pieces = ref.pre_tokenizer is None  # SentencePiece
    normal = ref.normalizer.normalize_str if ref.normalizer and not pieces else str
    count, back, wrong = 0, 0, Counter[str]()
    example = ""
    for text, a, b, record in zip(cases, want, plain, found, strict=True):
        ids, ids_plain, decoded, same = record.split("\1")
        # The decoder of `tokenizers` takes the letters of an added token for bytes.
        lost = OTHERS[1] in text and not pieces
        right = normal(text) if lost else ref.decode(a, skip_special_tokens=False)
        problems = {
            "tokens": ids != " ".join(map(str, a)),
            "plain tokens": ids_plain != " ".join(map(str, b)),
            "decoded texts": decoded != right,
            "streams": same != "same",
        }
        wrong.update(k for k, bad in problems.items() if bad)
        if any(problems.values()) and not example:
            example = f"first: {ascii(text[:200])}\n      have {ids[:200]}\n      want {a[:40]}"
        count += len(a)
        back += decoded == normal(text)
    check(not wrong, f"{name}: wrong {dict(wrong)}; {example}")
    return f"{len(cases)} texts, {count:,} tokens equal; {back} texts come back unchanged"


# ---- tokenizers made here ----


def small_tokenizer(rules: str, cases: list[str]) -> str:
    """A tokenizer.json with 800 tokens, trained on these texts."""
    if rules == "pieces":
        return small_pieces(cases)
    t = Tokenizer(models.BPE())
    byte = pre_tokenizers.ByteLevel(add_prefix_space=False, use_regex=rules == "smollm")
    if rules == "smollm":
        first: pre_tokenizers.PreTokenizer = pre_tokenizers.Digits(individual_digits=True)
    else:
        first = pre_tokenizers.Split(Regex(RULES[rules]), "isolated")
    t.pre_tokenizer = pre_tokenizers.Sequence([first, byte])
    if rules == "gpt-2":
        t.pre_tokenizer = pre_tokenizers.ByteLevel(add_prefix_space=False, use_regex=True)
    if rules == "qwen2":
        t.normalizer = normalizers.NFC()
    t.decoder = decoders.ByteLevel()
    alphabet = pre_tokenizers.ByteLevel.alphabet()
    trainer = trainers.BpeTrainer(vocab_size=800, initial_alphabet=alphabet, show_progress=False)
    t.train_from_iterator(cases, trainer)
    t.add_special_tokens(CONTROLS)
    t.add_tokens(OTHERS)
    j = json.loads(t.to_str())
    j["model"]["ignore_merges"] = rules == "llama-bpe"
    for a in j["added_tokens"]:
        a["normalized"] = False
    return json.dumps(j, ensure_ascii=False)


def small_pieces(cases: list[str]) -> str:
    """The same in the way of SentencePiece: every way to put a token together is a merge."""
    t = Tokenizer(models.BPE())
    t.pre_tokenizer = pre_tokenizers.Metaspace()
    letters = [c for c in map(chr, range(33, 127))] + ["▁", "é", "ß", "世", "界"]
    trainer = trainers.BpeTrainer(vocab_size=700, initial_alphabet=letters, show_progress=False)
    t.train_from_iterator((c for c in cases if c.isascii()), trainer)
    learned = json.loads(t.to_str())["model"]["vocab"]
    names = ["<unk>", *CONTROLS, *(f"<0x{b:02X}>" for b in range(256)), *OTHERS]
    names += sorted(learned, key=lambda w: learned[w])
    vocab = {w: i for i, w in enumerate(names)}
    merges = []
    for w in sorted(learned, key=lambda w: learned[w]):
        ways = [(w[:i], w[i:]) for i in range(1, len(w))]
        ways = [(a, b) for a, b in ways if a in vocab and b in vocab]
        merges += [list(x) for x in sorted(ways, key=lambda x: (vocab[x[0]], vocab[x[1]]))]
    added = [
        {
            "id": vocab[w],
            "content": w,
            "special": w not in OTHERS,
            **{k: False for k in ("single_word", "lstrip", "rstrip", "normalized")},
        }
        for w in ["<unk>", *CONTROLS, *OTHERS]
    ]
    space = {"String": " "}
    steps = [
        {"type": "Replace", "pattern": {"String": "▁"}, "content": " "},
        {"type": "ByteFallback"},
        {"type": "Fuse"},
        {"type": "Strip", "content": " ", "start": 1, "stop": 0},
    ]
    j = {
        "version": "1.0",
        "truncation": None,
        "padding": None,
        "added_tokens": added,
        "normalizer": {
            "type": "Sequence",
            "normalizers": [
                {"type": "Prepend", "prepend": "▁"},
                {"type": "Replace", "pattern": space, "content": "▁"},
            ],
        },
        "pre_tokenizer": None,
        "post_processor": None,
        "decoder": {"type": "Sequence", "decoders": steps},
        "model": {
            "type": "BPE",
            "dropout": None,
            "unk_token": "<unk>",
            "continuing_subword_prefix": None,
            "end_of_word_suffix": None,
            "fuse_unk": True,
            "byte_fallback": True,
            "vocab": vocab,
            "merges": merges,
        },
    }
    return json.dumps(j, ensure_ascii=False)


def as_gguf(
    text: str,
    rules: str,
    path: Path,
    arch: str = "llama",
    more: Callable[[gguf.GGUFWriter], None] = lambda _w: None,
) -> None:
    """`more` writes what makes a whole model of it (llm_tiny.py)."""
    j = json.loads(text)
    words = dict(j["model"]["vocab"]) | {a["content"]: a["id"] for a in j["added_tokens"]}
    kinds = {a["id"]: 3 if a["special"] else 4 for a in j["added_tokens"]}
    names = sorted(words, key=lambda w: words[w])
    w = gguf.GGUFWriter(path, arch)
    pieces = rules == "pieces"
    w.add_tokenizer_model("llama" if pieces else "gpt2")
    w.add_tokenizer_pre("default" if pieces else rules)
    w.add_token_list(names)
    if pieces:  # no merges, only a score for every token, like real files
        kinds |= {words[f"<0x{b:02X}>"]: 6 for b in range(256)} | {0: 2}
        w.add_token_scores([-float(i) for i in range(len(names))])
    else:
        merges = j["model"]["merges"]
        w.add_token_merges([m if isinstance(m, str) else " ".join(m) for m in merges])
    w.add_token_types([kinds.get(i, 1) for i in range(len(names))])
    w.add_bos_token_id(words[CONTROLS[0]])
    w.add_add_bos_token(False)
    more(w)
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()


def compare_words(exe: Path, path: Path, ref: Tokenizer, cases: list[str], tmp: Path) -> None:
    """Where the texts are cut. A wrong cut does not always change the tokens."""
    (tmp / "in.txt").write_bytes("".join(cases).encode())
    said = run(exe, path, "words", tmp / "in.txt", tmp / "out.txt")
    check(not said, f"{path.name}, words: {said[:200]}")
    found = (tmp / "out.txt").read_bytes().decode().split("")
    bad, count = [], 0
    for text, have in zip(cases, found, strict=True):
        want = [text[a:b] for _, (a, b) in ref.pre_tokenizer.pre_tokenize_str(text)]
        count += len(want)
        if have != "".join(want):
            bad.append(f"{ascii(text[:80])}: {ascii(have[:200])} instead of {ascii(want[:20])}")
    check(not bad, f"{path.name}: {len(bad)} texts are cut differently; {bad[:1]}")
    print(f"  {count:,} words in {len(cases)} texts, every character of Unicode among them")


def small(exe: Path, tmp: Path) -> None:
    cases = texts()
    everything = list(every_character())
    more = LONG + [
        c + t + d
        for t in CONTROLS + OTHERS
        for c in ("", "a", " ", "e\u0301")
        for d in ("", ">", "b")
    ]
    for rules in RULES:
        text = small_tokenizer(rules, cases)
        (tmp / "tokenizer.json").write_text(text, encoding="utf-8", newline="\n")
        as_gguf(text, rules, tmp / f"{rules}.gguf")
        for path in (tmp / "tokenizer.json", tmp / f"{rules}.gguf"):
            ref = Tokenizer.from_str(text)
            if path.suffix == ".json" and rules != "pieces":
                compare_words(exe, path, ref, cases + everything, tmp)
            print(f"{rules}, {path.name}:", compare(exe, path, ref, cases + more, tmp, path.name))


Damage = Callable[[bytes, random.Random], bytes]


def fuzz(exe: Path, tmp: Path, count: int, seed: int, damage: Damage) -> None:
    """Damaged tokenizers, and a text that is not UTF-8."""
    for rules in ("pieces", "qwen2"):
        fuzz_one(exe, tmp, rules, count // 2, seed, damage)


def fuzz_one(exe: Path, tmp: Path, rules: str, count: int, seed: int, damage: Damage) -> None:
    text = small_tokenizer(rules, texts()[:500])
    (tmp / "tokenizer.json").write_text(text, encoding="utf-8", newline="\n")
    as_gguf(text, rules, tmp / "damaged.gguf")
    good = {"json": text.encode(), "gguf": (tmp / "damaged.gguf").read_bytes()}
    rng = random.Random(seed)
    noise = " ".join(texts()[:200]).encode() + bytes(range(256)) * 2 + rng.randbytes(20000)
    (tmp / "noise.txt").write_bytes(noise + b"\xe2\x82")
    for suffix in good:
        path = tmp / ("tokenizer.json" if suffix == "json" else "damaged.gguf")
        said = run(exe, path, "touch", tmp / "noise.txt")
        check(said.startswith("ok "), f"a text that is not UTF-8, {suffix}: {said[:200]}")

    def one(i: int) -> tuple[str, str]:
        suffix = "json" if i % 2 else "gguf"
        path = tmp / f"tokenizer{i}.{suffix}"
        path.write_bytes(damage(good[suffix], random.Random(seed * 1000003 + i)))
        try:
            out = run(exe, path, "touch", tmp / "noise.txt", timeout=10)
        except Exception as e:  # a crash, or too slow
            out = str(e)
        ok = re.match(r"(E06\d\d: .|ok )", out) is not None
        if ok:
            path.unlink()
        return out[:5] if ok else "bad", "" if ok else f"damaged tokenizer {path}: {out[:300]}"

    said_all: Counter[str] = Counter()
    with ThreadPoolExecutor(2) as pool:
        for code, problem in pool.map(one, range(count)):
            said_all[code.strip()] += 1
            check(not problem, problem)
    print(
        f"fuzz: {count} damaged tokenizers, {rules}:",
        ", ".join(f"{k} {n}" for k, n in sorted(said_all.items())),
    )


# ---- the models that are there ----


def every_character() -> Iterable[str]:
    """Every character that has a name or a use: between letters, after ' and with marks."""
    chosen = [c for c in (*range(0x32400), *range(0xE0000, 0xE0200), 0x10FFFF) if c not in (1, 2)]
    chosen = [c for c in chosen if not 0xD800 <= c < 0xE000]
    for i in range(0, len(chosen), 16):
        yield "".join(f"a{chr(c)}b '{chr(c)} {chr(c)}\u0301\u0323" for c in chosen[i : i + 16])


def conversations(cases: list[str], count: int) -> list[tuple[bool, list[dict[str, str]]]]:
    rng = random.Random(5)
    out = []
    for _ in range(count):
        roles = (
            [["system"], []][rng.randrange(2)]
            + ["user", "assistant"] * rng.randint(0, 3)
            + ["user"]
        )
        messages = [{"role": r, "content": rng.choice(cases)} for r in roles]
        out.append((rng.random() < 0.8, messages))
    return out


def chat(exe: Path, folder: Path, path: Path, cases: list[str], tmp: Path) -> None:
    from transformers import AutoTokenizer

    ref = AutoTokenizer.from_pretrained(folder)
    granite = "granite" in folder.name
    if granite:  # its template asks for the date itself
        ask = "strftime_now('%B %d, %Y')"
        assert ask in ref.chat_template
        ref.chat_template = ref.chat_template.replace(ask, "'December 24, 2026'")
    talks = conversations(cases, 300)
    fields = (
        "\1".join(["answer" if a else "end", *(x for m in ms for x in (m["role"], m["content"]))])
        for a, ms in talks
    )
    (tmp / "in.txt").write_bytes("\2".join(fields).encode())
    said = run(exe, path, "chat", tmp / "in.txt", tmp / "out.txt")
    check(not said, f"{path.name}: {said}")
    found = (tmp / "out.txt").read_bytes().decode().split("\2")
    bad = wrong = 0
    # The file itself: transformers 5 builds SmolLM2's tokenizer anew, without its rule for digits.
    file = Tokenizer.from_file(str(folder / "tokenizer.json"))
    last = "<|eot_id|>" if "llama" in folder.name else "<|im_end|>"
    last = "<|end_of_text|>" if granite else last
    ends = ref.convert_tokens_to_ids(last)
    controls = [t.content for t in ref.added_tokens_decoder.values()]
    for (answer, messages), both in zip(talks, found, strict=True):
        have, tokens = both.rsplit("\1", 1)
        ids = [int(t) for t in tokens.split(" ")]
        want = ref.apply_chat_template(
            messages, tokenize=False, add_generation_prompt=answer, date_string="24 Dec 2026"
        )
        if any(c in m["content"] for m in messages for c in controls):
            # A message cannot end itself, or start another one: only we write control tokens.
            system = "llama" in folder.name or messages[0]["role"] != "system"
            turns = len(messages) + (system and messages[0]["role"] != "system")
            wrong += ids.count(ends) != turns
        else:
            wrong += ids != file.encode(want, add_special_tokens=False).ids
        # Scepter puts the first token in front of the tokens, not of the text.
        want = want.removeprefix(ref.bos_token) if "llama" in folder.name else want
        if have != want:
            bad += 1
            if bad == 1:
                print(f"      have {ascii(have[:300])}\n      want {ascii(want[:300])}")
    check(bad == 0, f"{path.name}: {bad} conversations are written differently")
    check(wrong == 0, f"{path.name}: {wrong} conversations become other tokens")
    print(f"  {len(talks)} conversations written and cut into tokens like transformers does")


def speed(exe: Path, path: Path, json_file: Path, tmp: Path) -> None:
    """The documentation of Scepter as one text, on one thread, without words from the last time."""
    text = "".join(p.read_text(encoding="utf-8") for p in sorted((ROOT / "docs").rglob("*.md")))
    for name, sample in (("docs", text), ("languages", "\n".join(texts()))):
        (tmp / "speed.txt").write_bytes(sample.encode())
        load, line = run(exe, path, "speed", tmp / "speed.txt").splitlines()
        best, back, count, _ = line.split(" ")
        # `encode_batch_fast` leaves out the positions in the text, like Scepter. `tokenizers` may
        # keep the words that it knows from the run before; Scepter starts without any.
        times, n = [], 0
        ref = Tokenizer.from_file(str(json_file))
        for _ in range(6):
            start = time.perf_counter()
            n = len(ref.encode_batch_fast([sample], add_special_tokens=False)[0].ids)
            times.append((time.perf_counter() - start) * 1000)
        check(n == int(count), f"{path.name}, {name}: {count} tokens instead of {n}")
        mb = len(sample.encode()) / 1e6
        print(
            f"  {name}, {mb:.1f} MB, {n:,} tokens: {float(best):.0f} ms,"
            f" decoding {float(back):.0f} ms;"
            f" tokenizers {min(times):.0f} ms (median {statistics.median(times):.0f});"
            f" loading {float(load):.0f} ms"
        )


def real(exe: Path, tmp: Path, timed: bool) -> None:
    cases = texts()
    folders = sorted(p.parent for p in MODELS.glob("*/tokenizer.json"))
    if not folders:
        print(f"skipped: no tokenizers in {MODELS} (python tools/download_models.py)")
    everything = list(every_character())
    for folder in folders:
        files = sorted((MODELS / f"{folder.name}-gguf").glob("*.gguf"))
        for path in (folder / "tokenizer.json", *files):
            ref = reference(folder / "tokenizer.json", path if path in files else None)
            name = f"{folder.name}, {path.name}"
            print(f"{name}:", compare(exe, path, ref, cases, tmp, name), flush=True)
        ref = reference(folder / "tokenizer.json", None)
        said = compare(
            exe, folder / "tokenizer.json", ref, everything, tmp, f"{folder.name}, characters"
        )
        print("  every character:", said, flush=True)
        if files and folder.name != "prosparse-1b":  # that one comes without a template
            chat(exe, folder, files[0], cases, tmp)
        if timed:
            speed(
                exe,
                files[0] if files else folder / "tokenizer.json",
                folder / "tokenizer.json",
                tmp,
            )
