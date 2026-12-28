# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["torch==2.14.1", "transformers==5.27.1", "peft==0.22.0", "av==19.1.0", "numpy>=2.2,<3"]
# [[tool.uv.index]]
# name = "pytorch"
# url = "https://download.pytorch.org/whl/cu130"
# explicit = true
# [tool.uv.sources]
# torch = { index = "pytorch" }
# ///
"""Teaches Whisper from the transcripts people put right in Scanner Map.

Fetches the examples, learns from most of them, tries itself on the rest, and sends the new model back if it does better.
Nothing is sent anywhere but to your own Scanner Map.
"""
import argparse
import difflib
import hashlib
import io
import json
import math
import os
import platform
import random
import re
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")
os.environ.setdefault("TRANSFORMERS_VERBOSITY", "error")

HERE = Path(__file__).resolve().parent
RATE = 16_000
PIECE = 16 << 20
MOST_WORDS = 440  # Whisper writes at most 448 tokens at a time
BATCH = 8
EFFORT = {"light": 3, "normal": 8, "thorough": 16}  # times through all examples, at most
PATIENCE = 3  # stop after this many rounds without getting better
RATE_OF_LEARNING = 1e-4


class Trouble(Exception):
    """Something to tell the person, without a page of technical detail."""


class ScannerMap:
    def __init__(self, address, key):
        self.address, self.key, self.told = address.rstrip("/"), key, 0.0

    def ask(self, method, path, body=None, kind="application/json", tries=5):
        headers = {"x-training-key": self.key, "x-scanner-map": "1", "user-agent": "scanner-map-trainer", "content-type": kind}
        for n in range(tries):
            try:
                request = urllib.request.Request(self.address + path, data=body, method=method, headers=headers)
                with urllib.request.urlopen(request, timeout=120) as r:
                    return r.read()
            except urllib.error.HTTPError as e:
                text = e.read().decode("utf-8", "replace")
                if e.code < 500 or n == tries - 1:
                    try:
                        text = json.loads(text)["error"]
                    except (ValueError, KeyError, TypeError):
                        text = f"error {e.code}"
                    raise Trouble(f"Scanner Map said: {text}") from None
            except OSError as e:
                if n == tries - 1:
                    raise Trouble(f"Can't reach Scanner Map at {self.address}. Is it running, and is this computer on the same network? ({e})") from None
            time.sleep(2**n)

    def tell(self, step, part=None, **more):
        """Shows how far it is, here and in Scanner Map. Never stops the work."""
        now = time.time()
        if part is None or more or now - self.told > 2:
            print(f"  {step}" + (f" ({part:.0%})" if part is not None else ""), flush=True)
            self.told = now
            try:
                self.ask("POST", "/api/trainer/progress", json.dumps({"computer": platform.node(), "step": step, "part": part, **more}).encode(), tries=1)
            except Trouble as e:
                print(f"  (Couldn't show that in Scanner Map: {e})", flush=True)


def fetch_examples(server, plan, folder):
    folder.mkdir(exist_ok=True)
    for n, e in enumerate(plan["examples"]):
        file = folder / f"{e['id']}-{e['durationMs']}.audio"  # a new database starts counting again
        if not file.exists():
            file.write_bytes(server.ask("GET", f"/api/trainer/examples/{e['id']}"))
        e["file"] = file
        server.tell("Fetching the recordings", (n + 1) / len(plan["examples"]))
    lines = [json.dumps({"audio": e["file"].name, "text": e["text"], "heard": e["heard"], "segments": e["segments"]}, ensure_ascii=False) for e in plan["examples"]]
    (folder / "examples.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")


def fetch_pattern(server, ref, folder):
    """The model as whisper.cpp has it, checked against its published fingerprint."""
    folder.mkdir(exist_ok=True)
    file = folder / ref["name"]
    if file.exists() and file.stat().st_size == ref["sizeBytes"]:
        return file
    part, seen = file.with_suffix(".part"), hashlib.sha256()
    with urllib.request.urlopen(ref["url"], timeout=60) as r, open(part, "wb") as out:
        while data := r.read(1 << 20):
            out.write(data)
            seen.update(data)
            server.tell("Downloading the original model", min(1.0, out.tell() / ref["sizeBytes"]))
    if seen.hexdigest() != ref["sha256"]:
        part.unlink()
        raise Trouble("The original model didn't arrive whole. Start again.")
    part.replace(file)
    return file


def split(examples):
    """Into those to learn from, those to tell when to stop, and those for the final test.

    An example always lands in the same group, so later runs can be compared, and the test never holds what was learned."""
    def group(e):
        n = int(hashlib.sha256(str(e["id"]).encode()).hexdigest(), 16) % 100
        return "test" if n < 18 else "watch" if n < 30 else "learn"
    groups = {"learn": [], "watch": [], "test": []}
    for e in examples:
        groups[group(e)].append(e)
    return groups["learn"], groups["watch"], groups["test"]


def words(text):
    return re.sub(r"[^\w\s']", " ", text.lower()).split()


def mistakes(said, heard):
    """Words wrong, missing or too many: the usual measure."""
    a, b = words(said), words(heard)
    row = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        before, row[0] = row[0], i
        for j, y in enumerate(b, 1):
            before, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, before + (x != y))
    return row[-1]


def share_wrong(examples, heard):
    return sum(mistakes(e["text"], h) for e, h in zip(examples, heard)) / max(1, sum(len(words(e["text"])) for e in examples))


def timed(e):
    """The corrected words with the times of the parts the engine heard, so the model doesn't forget how to tell time."""
    parts = [s for s in e["segments"] or [] if s["text"].strip() and s["endMs"] > s["startMs"]]
    if not parts or not e["text"].strip():
        return None
    old = [(w, n) for n, s in enumerate(parts) for w in s["text"].split()]
    new = e["text"].split()
    plain = lambda w: re.sub(r"\W", "", w.lower())
    place, last = [None] * len(new), 0
    for _, a0, a1, b0, b1 in difflib.SequenceMatcher(None, [plain(w) for w, _ in old], [plain(w) for w in new], autojunk=False).get_opcodes():
        for k in range(b0, b1):
            if a1 > a0:
                last = old[a0 + min(k - b0, a1 - a0 - 1)][1]
            place[k] = last
    at = lambda ms: f"<|{min(30.0, round(ms / 20) / 50):.2f}|>"
    text = ""
    for n, s in enumerate(parts):
        mine = " ".join(w for w, p in zip(new, place) if p == n)
        if mine:
            text += f"{at(s['startMs'])} {mine}{at(s['endMs'])}"
    return text


def sound(file):
    import av
    import numpy as np
    out = []
    with av.open(str(file)) as box:
        to = av.AudioResampler(format="flt", layout="mono", rate=RATE)
        for frame in box.decode(audio=0):
            out += [f.to_ndarray().reshape(-1) for f in to.resample(frame)]
        out += [f.to_ndarray().reshape(-1) for f in to.resample(None)]
    return np.concatenate(out).astype(np.float32) if out else np.zeros(RATE, np.float32)


class Lesson:
    def __init__(self, plan, device, cache=None):
        import torch
        from transformers import WhisperForConditionalGeneration, WhisperProcessor
        self.torch, self.device, self.plan = torch, device, plan
        self.english = plan["source"].endswith(".en")
        self.talk = {} if self.english else {"language": plan["language"] or "en", "task": "transcribe"}
        self.half = (torch.bfloat16 if torch.cuda.is_bf16_supported() else torch.float16) if device == "cuda" else torch.float32
        self.processor = WhisperProcessor.from_pretrained(plan["source"], cache_dir=cache, **self.talk)
        self.model = WhisperForConditionalGeneration.from_pretrained(plan["source"], cache_dir=cache, dtype=self.half).to(device)
        self.micro = BATCH if device != "cuda" else max(1, min(BATCH, int(torch.cuda.mem_get_info()[0] / 1.5e9)))

    def prepare(self, examples):
        tok, usable = self.processor.tokenizer, []
        for e in examples:
            try:
                e["mel"] = self.processor.feature_extractor(sound(e["file"]), sampling_rate=RATE, return_tensors="pt").input_features[0]
            except Exception as err:  # one unreadable recording isn't worth stopping for
                print(f"  Leaving out example {e['id']}: {err}")
                continue
            tok.set_prefix_tokens(predict_timestamps=False)
            e["plain"] = tok(e["text"]).input_ids
            tok.set_prefix_tokens(predict_timestamps=True)
            with_times = timed(e)
            e["timed"] = tok(with_times).input_ids if with_times else None
            if len(e["plain"]) <= MOST_WORDS:
                usable.append(e)
        return usable

    def loss(self, batch, labels):
        torch = self.torch
        start = self.model.config.decoder_start_token_id
        longest = max(len(x) for x in labels)
        target = torch.full((len(labels), longest), -100)
        for n, x in enumerate(labels):
            target[n, : len(x)] = torch.tensor(x)
        # The first token is what the decoder is started with.
        inputs = target.clone()
        inputs[inputs == -100] = self.processor.tokenizer.pad_token_id
        assert (inputs[:, 0] == start).all()
        mel = torch.stack([e["mel"] for e in batch]).to(self.device, self.half)
        with torch.autocast(self.device, dtype=self.half, enabled=self.device == "cuda"):
            out = self.model(input_features=mel, decoder_input_ids=inputs[:, :-1].to(self.device)).logits
        return torch.nn.functional.cross_entropy(out.float().transpose(1, 2), target[:, 1:].to(self.device), ignore_index=-100)

    def shrink(self, e):
        """Another program may be using the card. True when a smaller helping is worth a try."""
        if not isinstance(e, self.torch.OutOfMemoryError) or self.micro == 1:
            return False
        self.torch.cuda.empty_cache()
        self.micro //= 2
        return True

    def listen(self, examples, tell):
        self.model.eval()
        heard = []
        while len(heard) < len(examples):
            some = examples[len(heard) : len(heard) + self.micro]
            mel = self.torch.stack([e["mel"] for e in some]).to(self.device, self.half)
            try:
                with self.torch.no_grad():
                    ids = self.model.generate(input_features=mel, max_new_tokens=220, **self.talk)
            except RuntimeError as e:
                if self.shrink(e):
                    continue
                raise
            heard += self.processor.batch_decode(ids, skip_special_tokens=True)
            tell(len(heard) / len(examples))
        return heard

    def watch(self, examples):
        self.model.eval()
        total = 0.0
        with self.torch.no_grad():
            for e in examples:
                total += self.loss([e], [e["plain"]]).item()
        return total / max(1, len(examples))

    def learn(self, learn, watch, rounds, tell):
        from peft import LoraConfig, get_peft_model
        torch = self.torch
        self.model.config.apply_spec_augment = True
        self.model.config.mask_time_prob = 0.05
        self.model = get_peft_model(self.model, LoraConfig(r=32, lora_alpha=64, lora_dropout=0.05, target_modules=["q_proj", "k_proj", "v_proj", "out_proj", "fc1", "fc2"]))
        mine = [p for p in self.model.parameters() if p.requires_grad]
        steps = max(1, rounds * math.ceil(len(learn) / BATCH))
        how = torch.optim.AdamW(mine, lr=RATE_OF_LEARNING, weight_decay=0.01)
        warm = max(1, min(50, steps // 10))
        pace = torch.optim.lr_scheduler.LambdaLR(how, lambda n: min((n + 1) / warm, max(0.05, 1 - n / steps)))
        scaler = torch.amp.GradScaler(self.device, enabled=self.half == torch.float16)
        dice = random.Random(7)
        best, best_at, kept, done = self.watch(watch), 0, None, 0
        for turn in range(1, rounds + 1):
            self.model.train()
            order = dice.sample(learn, len(learn))
            for i in range(0, len(order), BATCH):
                self.step(order[i : i + BATCH], dice, how, scaler, mine)
                pace.step()
                done += 1
                tell(f"Learning, round {turn} of at most {rounds}", done / steps)
            now = self.watch(watch)
            print(f"  After round {turn}: {now:.4f} (best so far {best:.4f})", flush=True)
            if now < best:
                best, best_at = now, turn
                kept = {k: v.detach().to("cpu", copy=True) for k, v in self.model.named_parameters() if v.requires_grad}
            elif turn - best_at >= PATIENCE:
                break
        if kept is None:
            return False
        with torch.no_grad():
            for k, v in self.model.named_parameters():
                if k in kept:
                    v.copy_(kept[k])
        self.model.eval()
        self.model = self.model.merge_and_unload()
        return True

    def step(self, batch, dice, how, scaler, mine):
        labels = [e["timed"] if e["timed"] and dice.random() < 0.5 else e["plain"] for e in batch]
        while True:
            try:
                for i in range(0, len(batch), self.micro):
                    some = batch[i : i + self.micro]
                    scaler.scale(self.loss(some, labels[i : i + self.micro]) * len(some) / len(batch)).backward()
                break
            except RuntimeError as e:
                how.zero_grad(set_to_none=True)
                if not self.shrink(e):
                    raise
        scaler.unscale_(how)
        self.torch.nn.utils.clip_grad_norm_(mine, 1.0)
        scaler.step(how)
        scaler.update()
        how.zero_grad(set_to_none=True)


def send(server, file, note):
    total, name = file.stat().st_size, file.name
    with open(file, "rb") as f:
        at = 0
        while data := f.read(PIECE):
            server.ask("PUT", f"/api/trainer/model/{name}?at={at}&total={total}", data, "application/octet-stream")
            at += len(data)
            server.tell("Sending the new model to Scanner Map", at / total)
    server.ask("POST", f"/api/trainer/model/{name}", json.dumps(note).encode())


def run(server, options):
    print("Asking Scanner Map for the examples...", flush=True)
    plan = json.loads(server.ask("GET", "/api/trainer/plan"))
    count = len(plan["examples"])
    if count < plan["least"] and not options.only_fetch:
        raise Trouble(f"There are {count} checked transcripts. Learning needs at least {plan['least']}, and several hundred make a real difference.")
    fetch_examples(server, plan, HERE / "examples")
    if options.only_fetch:
        server.tell("The examples are in the 'examples' folder", done=True)
        return
    server.tell("Getting ready")
    import torch
    device = "cuda" if torch.cuda.is_available() and not options.cpu else "cpu"
    if device == "cpu" and not options.cpu:
        raise Trouble("No NVIDIA graphics card was found, or its driver is too old (580 or newer is needed). Run this on a computer with one. With --cpu it works without, but takes hours or days.")
    pattern = fetch_pattern(server, plan["ggml"], HERE / "models")
    server.tell(f"Loading {plan['source']}")
    lesson = Lesson(plan, device)
    usable = lesson.prepare(plan["examples"])
    learn, watch, test = split(usable)
    if min(len(watch), len(test)) < 3:
        raise Trouble("Too few of the recordings can be used. Check some more transcripts first.")
    print(f"  Learning from {len(learn)}, watching {len(watch)}, testing with {len(test)} on {device}.", flush=True)
    before = share_wrong(test, lesson.listen(test, lambda p: server.tell("Testing the model as it is", p)))
    better = lesson.learn(learn, watch, options.rounds or EFFORT.get(plan["effort"], EFFORT["normal"]), server.tell)
    after = share_wrong(test, lesson.listen(test, lambda p: server.tell("Testing the new model", p))) if better else before
    print(f"  Words wrong in {len(test)} recordings it never learned from: {before:.1%} before, {after:.1%} now.", flush=True)
    if after >= before and not options.send_anyway:
        server.tell("The new model wasn't better, so the present one stays. More checked transcripts will help.", done=True, before=before, after=after)
        return
    server.tell("Saving the new model")
    import ggml
    tables = {k: v.detach().float().cpu().numpy() for k, v in lesson.model.state_dict().items()}
    file = HERE / "models" / f"trained-{plan['base']}-{time.strftime('%Y%m%d-%H%M')}.bin"
    ggml.write(pattern, tables, file)
    send(server, file, {"base": plan["base"], "before": before, "after": after, "examples": len(learn), "tested": len(test)})
    print("\nDone. Open Scanner Map, Settings > Training, to use the new model.", flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--only-fetch", action="store_true", help="only save the examples here, for other tools")
    p.add_argument("--cpu", action="store_true", help="work without a graphics card, very slowly")
    p.add_argument("--rounds", type=int, help="times through all examples, at most")
    p.add_argument("--send-anyway", action="store_true", help="send the model even if it isn't better")
    options = p.parse_args()
    place = json.loads((HERE / "scanner-map.json").read_text(encoding="utf-8"))
    server = ScannerMap(place["address"], place["key"])
    try:
        run(server, options)
    except (Trouble, KeyboardInterrupt) as e:
        why = str(e) or "Stopped by hand."
        print(f"\n{why}", file=sys.stderr)
        server.tell("Stopped", done=True, error=why)
        return 1
    except Exception as e:
        server.tell("Stopped", done=True, error=f"{type(e).__name__}: {e}"[:500])
        raise
    return 0


if __name__ == "__main__":
    sys.exit(main())
