"""Writes a trained Whisper model as a ggml file for whisper.cpp.

The original ggml file is the pattern: its header, word list and sound filters are taken over as they are,
and each table of numbers is replaced by the trained one, stored the same way.
"""
import struct

import numpy as np

MAGIC = 0x67676D6C
F32, F16, Q5_0, Q5_1 = 0, 1, 6, 7
BLOCK = 32
NAMES = {  # Hugging Face's names for the parts of a layer, and whisper.cpp's
    "self_attn.k_proj": "attn.key", "self_attn.q_proj": "attn.query", "self_attn.v_proj": "attn.value", "self_attn.out_proj": "attn.out",
    "self_attn_layer_norm": "attn_ln", "encoder_attn.k_proj": "cross_attn.key", "encoder_attn.q_proj": "cross_attn.query",
    "encoder_attn.v_proj": "cross_attn.value", "encoder_attn.out_proj": "cross_attn.out", "encoder_attn_layer_norm": "cross_attn_ln",
    "fc1": "mlp.0", "fc2": "mlp.2", "final_layer_norm": "mlp_ln",
}
WHOLE = {
    "encoder.layer_norm": "encoder.ln_post", "decoder.layer_norm": "decoder.ln", "decoder.embed_tokens": "decoder.token_embedding",
    "encoder.conv1": "encoder.conv1", "encoder.conv2": "encoder.conv2",
}


def rename(name):
    name = name.removeprefix("model.")
    if name == "proj_out.weight":
        return None  # the same numbers as the word table
    if name.endswith("embed_positions.weight"):
        return name.split(".")[0] + ".positional_embedding"
    body, kind = name.rsplit(".", 1)
    if body in WHOLE:
        return f"{WHOLE[body]}.{kind}"
    side, _, layer, part = body.split(".", 3)
    return f"{side}.blocks.{layer}.{NAMES[part]}.{kind}"


def _nibbles(q):
    low = (q & 0x0F).astype(np.uint8)
    packed = low[:, :16] | (low[:, 16:] << 4)
    high = np.packbits((q >> 4).astype(np.uint8), axis=1, bitorder="little")
    return high, packed


def q5_0(x):
    b = x.reshape(-1, BLOCK).astype(np.float32)
    top = b[np.arange(len(b)), np.abs(b).argmax(axis=1)]
    d = top / -16.0
    inv = np.divide(1.0, d, out=np.zeros_like(d), where=d != 0)
    q = np.clip(np.trunc(b * inv[:, None] + 16.5), 0, 31).astype(np.uint8)
    high, low = _nibbles(q)
    return np.hstack([d.astype("<f2").reshape(-1, 1).view(np.uint8), high, low]).tobytes()


def q5_1(x):
    b = x.reshape(-1, BLOCK).astype(np.float32)
    least = b.min(axis=1)
    d = (b.max(axis=1) - least) / 31.0
    inv = np.divide(1.0, d, out=np.zeros_like(d), where=d != 0)
    q = np.clip(np.trunc((b - least[:, None]) * inv[:, None] + 0.5), 0, 31).astype(np.uint8)
    high, low = _nibbles(q)
    return np.hstack([d.astype("<f2").reshape(-1, 1).view(np.uint8), least.astype("<f2").reshape(-1, 1).view(np.uint8), high, low]).tobytes()


STORE = {F32: lambda x: x.astype("<f4").tobytes(), F16: lambda x: x.astype("<f2").tobytes(), Q5_0: q5_0, Q5_1: q5_1}
BYTES = {F32: lambda n: n * 4, F16: lambda n: n * 2, Q5_0: lambda n: n // BLOCK * 22, Q5_1: lambda n: n // BLOCK * 24}


def _head(src):
    """Reads everything before the tables, and returns it."""
    start = src.tell()
    magic, *_ = struct.unpack("<12i", src.read(48))
    if magic != MAGIC:
        raise ValueError("The original model file is damaged. Delete the 'models' folder and start again.")
    mels, ffts = struct.unpack("<2i", src.read(8))
    src.seek(mels * ffts * 4, 1)
    for _ in range(struct.unpack("<i", src.read(4))[0]):
        src.seek(struct.unpack("<I", src.read(4))[0], 1)
    end = src.tell()
    src.seek(start)
    return src.read(end - start)


def write(pattern, tables, out):
    """`tables`: name -> numpy array, by Hugging Face's names."""
    ours = {rename(k): v for k, v in tables.items() if rename(k)}
    with open(pattern, "rb") as src, open(out, "wb") as dst:
        dst.write(_head(src))
        while head := src.read(12):
            dims, letters, kind = struct.unpack("<3i", head)
            sizes = src.read(4 * dims)
            name = src.read(letters)
            shape = struct.unpack(f"<{dims}i", sizes)[::-1]
            count = int(np.prod(shape))
            src.seek(BYTES[kind](count), 1)
            table = ours.pop(name.decode())
            if table.size != count:
                raise ValueError(f"{name.decode()} has {table.size} numbers instead of {count}: this isn't the model the file was made from.")
            dst.write(head + sizes + name + STORE[kind](np.ascontiguousarray(table).reshape(shape)))
    if ours:
        raise ValueError(f"Not in the original file: {', '.join(sorted(ours)[:5])}")
