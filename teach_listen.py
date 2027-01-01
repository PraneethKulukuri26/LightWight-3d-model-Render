"""Teaches Head Lab which mouth shape belongs to which sound.

1. Lessons (Git Bash, in head_lab):  TEACH_TEXT=tests/lines.txt TEACH_OUT=folder cargo test lessons -- --ignored
2. .venv\\Scripts\\python.exe teach_listen.py folder head_lab\\assets\\listen.bin [--leave-out Zira]
With --leave-out, that voice and every 5th sentence are kept for the test only.
"""
import argparse
import os
import struct
from pathlib import Path

os.environ.setdefault("XLA_FLAGS", "--xla_cpu_multi_thread_eigen=true intra_op_parallelism_threads=3")
import jax
import jax.numpy as jnp
import numpy as np

SHAPES = "Rest Mbp Fv Th Td L S Sh K R W Aa Ah Eh Ee Oh Oo".split()
FEATURES, AROUND, SIZES = 33, 7, (160, 96)
ap = argparse.ArgumentParser()
ap.add_argument("lessons", type=Path)
ap.add_argument("out", type=Path)
ap.add_argument("--leave-out")
ap.add_argument("--steps", type=int, default=5000)
args = ap.parse_args()


def read(file):
    data, at = file.read_bytes(), 0
    while at < len(data):
        line, kind, n = struct.unpack_from("<3I", data, at)
        truth = np.frombuffer(data, np.uint8, n, at + 12)
        rows = np.frombuffer(data, "<f4", n * FEATURES, at + 12 + n).reshape(n, FEATURES)
        at += 12 + n + n * FEATURES * 4
        yield line, kind, truth, rows


train, test = [], []
for file in sorted(args.lessons.glob("*.bin")):
    for line, kind, truth, rows in read(file):
        unseen = file.stem == args.leave_out and line % 5 == 0
        if unseen and kind < 2:
            test.append((kind, truth, rows))
        elif file.stem != args.leave_out and not (args.leave_out and line % 5 == 0):
            train.append((truth, rows))

# One long list; each recording is padded, so a moment never hears its neighbour recording.
pad = lambda r: np.pad(r, ((AROUND, AROUND), (0, 0)), "edge")
X = np.concatenate([pad(r) for _, r in train])
Y = np.concatenate([np.pad(t, AROUND, constant_values=255) for t, _ in train])
good = np.flatnonzero(Y != 255)
X, Y = jnp.asarray(X), jnp.asarray(Y, jnp.int32)
window = jnp.arange(-AROUND, AROUND + 1)
share = np.bincount(np.asarray(Y)[good], minlength=17) / len(good)
weight = jnp.asarray(np.clip((1 / 17 / np.maximum(share, 1e-3)) ** 0.35, 0.5, 2.5))

key = jax.random.PRNGKey(0)
sizes = ((2 * AROUND + 1) * FEATURES, *SIZES, 17)
net = []
for a, b in zip(sizes, sizes[1:]):
    key, k = jax.random.split(key)
    net.append([jax.random.normal(k, (b, a)) * np.sqrt(2 / a), jnp.zeros(b)])


def run(net, x, key=None):
    for i, (w, b) in enumerate(net):
        x = x @ w.T + b
        if i + 1 < len(net):
            x = jax.nn.relu(x)
            if key is not None:
                key, k = jax.random.split(key)
                x = x * jax.random.bernoulli(k, 0.8, x.shape) / 0.8
    return x


def loss(net, x, y, key):
    lp = jax.nn.log_softmax(run(net, x, key))
    soft = 0.95 * jax.nn.one_hot(y, 17) + 0.05 / 17
    return -(weight[y] * (soft * lp).sum(-1)).mean() + 1e-5 * sum((w ** 2).sum() for w, _ in net)


@jax.jit
def step(net, m, v, t, key, x_all, y_all, ids):
    key, k = jax.random.split(key)
    x = x_all[ids[:, None] + window].reshape(len(ids), -1)
    g = jax.grad(loss)(net, x, y_all[ids], k)
    m = jax.tree.map(lambda m, g: 0.9 * m + 0.1 * g, m, g)
    v = jax.tree.map(lambda v, g: 0.999 * v + 0.001 * g * g, v, g)
    rate = 2e-3 * 0.5 * (1 + jnp.cos(jnp.pi * t / args.steps))
    net = jax.tree.map(lambda p, m, v: p - rate * (m / (1 - 0.9 ** (t + 1))) /
                       (jnp.sqrt(v / (1 - 0.999 ** (t + 1))) + 1e-8), net, m, v)
    return net, m, v, key


rng = np.random.default_rng(0)
m = jax.tree.map(jnp.zeros_like, net)
v = jax.tree.map(jnp.zeros_like, net)
for t in range(args.steps):
    net, m, v, key = step(net, m, v, t, key, X, Y, jnp.asarray(rng.choice(good, 1024)))

with open(args.out, "wb") as f:
    f.write(struct.pack("<I", len(net)))
    for w, b in net:
        w, b = np.asarray(w), np.asarray(b)
        scale = np.abs(w).max() / 32767
        f.write(struct.pack("<2If", *w.shape, scale))
        f.write(np.round(w / scale).astype("<i2").tobytes())
        f.write(b.astype("<f4").tobytes())
print(f"{args.out.name}: {args.out.stat().st_size / 1e3:.0f} kB, taught with {len(good):,} moments")
for kind, name in ((0, "clean"), (1, "changed")):
    if not any(k == kind for k, _, _ in test):
        continue
    truth = np.concatenate([t for k, t, _ in test if k == kind])
    said = np.concatenate([
        np.asarray(run(net, jnp.asarray(pad(r))[np.arange(len(r))[:, None] + np.arange(2 * AROUND + 1)]
                       .reshape(len(r), -1))).argmax(1) for k, _, r in test if k == kind])
    print(f"  unknown voice {args.leave_out}, {name}: {100 * (said == truth).mean():.0f}% of moments right;",
          " ".join(f"{s}:{100 * (said[truth == i] == i).mean():.0f}" for i, s in enumerate(SHAPES) if (truth == i).any()))
