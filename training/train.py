"""Trains src/effort_model.json from the output of examples/effort_features.rs. Needs numpy.

Speakers are split once and never mixed: 30 to train, 10 to choose settings, 10 for the final test.
Usage: python training/train.py effort.csv src/effort_model.json [--test]
"""
import json
import sys

import numpy as np

data = np.loadtxt(sys.argv[1], delimiter=",", dtype=np.float32)
speaker, effort, clipped, x = data[:, 0].astype(int), data[:, 1], data[:, 2] > 0, data[:, 3:]
# quiet and normal voices both count as "not loud"
y = np.maximum(effort, 0)
people = np.random.default_rng(1).permutation(np.unique(speaker))
split = {"train": people[:30], "eval": people[30:40], "test": people[40:]}
part = {k: np.isin(speaker, v) for k, v in split.items()}
print({k: (len(v), int(part[k].sum())) for k, v in split.items()})

mean, scale = x[part["train"]].mean(0), x[part["train"]].std(0) + 1e-3
z = (x - mean) / scale


def fit(hidden, decay, seed, steps=4000):
    rng = np.random.default_rng(seed)
    zt, yt = z[part["train"]], y[part["train"]]
    w = [rng.normal(0, 0.3, (hidden, z.shape[1])), np.zeros(hidden), rng.normal(0, 0.3, hidden), np.array(0.7)]
    m, v = [np.zeros_like(a) for a in w], [np.zeros_like(a) for a in w]
    best = (9.0, None)
    for step in range(1, steps + 1):
        i = rng.integers(0, len(zt), 512)
        h = np.tanh(zt[i] @ w[0].T + w[1])
        e = (h @ w[2] + w[3] - yt[i]) / len(i)
        back = np.outer(e, w[2]) * (1 - h * h)
        grad = [back.T @ zt[i] + decay * w[0], back.sum(0), h.T @ e + decay * w[2], e.sum()]
        rate = 0.01 * (1 - step / steps) + 1e-4
        for k in range(4):
            m[k] = 0.9 * m[k] + 0.1 * grad[k]
            v[k] = 0.999 * v[k] + 0.001 * grad[k] ** 2
            w[k] = w[k] - rate * (m[k] / (1 - 0.9**step)) / (np.sqrt(v[k] / (1 - 0.999**step)) + 1e-8)
        if step % 250 == 0:
            error = np.mean((predict(w, "eval") - y[part["eval"]]) ** 2)
            if error < best[0]:
                best = (error, [a.copy() for a in w])
    return best


def predict(w, name):
    return np.tanh(z[part[name]] @ w[0].T + w[1]) @ w[2] + w[3]


def report(w, name):
    p, e, c = predict(w, name), effort[part[name]], clipped[part[name]]
    print(f"{name}: mean absolute error {np.abs(p - np.maximum(e, 0)).mean():.2f}")
    for limit in (0.5, 0.7, 0.9, 1.1):
        for title, mask in (("clean", ~c), ("overdriven", c)):
            shares = {n: f"{100 * (p[mask & (e == v)] > limit).mean():.0f}%" for n, v in (("soft", -1), ("normal", 0), ("loud", 1), ("very loud", 2))}
            print(f"  above {limit} ({title}):", shares)


runs = [(fit(h, d, s), h, d) for h in (8, 16) for d in (1e-4, 1e-3) for s in (1, 2)]
for (error, _), h, d in runs:
    print(f"hidden {h}, decay {d}: eval error {error:.3f}")
error, w = min((r[0] for r in runs), key=lambda r: r[0])
report(w, "eval")
if "--test" in sys.argv:
    report(w, "test")
r = lambda a: np.round(np.asarray(a, dtype=float), 4).tolist()
json.dump({"mean": r(mean), "scale": r(scale), "hidden": r(w[0]), "hidden_bias": r(w[1]), "out": r(w[2]), "out_bias": r(w[3])}, open(sys.argv[2], "w"))
