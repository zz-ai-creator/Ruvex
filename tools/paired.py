"""Paired statistics for one predeclared comparison, independent of any engine."""
import math
from random import Random
from statistics import median

DRAWS = 10000
SEED = 71193


def quantile(values, p):
    if not values or not 0 < p <= 1:
        raise ValueError("empty sample or invalid percentile")
    return sorted(values)[math.ceil(len(values) * p) - 1]


def compare(candidate, reference, *, seed=SEED, regression_limit=1.05):
    """Keys are independent paired trial IDs. Each input cost is a trial median."""
    if set(candidate) != set(reference) or len(candidate) < 16:
        raise ValueError("require at least 16 complete pairs")
    trials = sorted(candidate)
    a = [candidate[t] for t in trials]
    b = [reference[t] for t in trials]
    if not all(type(v) in (int, float) and math.isfinite(v) and v > 0 for v in a + b):
        raise ValueError("invalid cost")
    ratios = [x / y for x, y in zip(a, b)]
    if any(not math.isfinite(x) or x <= 0 for x in ratios):
        raise ValueError("invalid ratio")
    ratio = median(ratios)
    slower = sum(x > 1 for x in ratios)
    rng = Random(seed)
    samples = [median(rng.choices(ratios, k=len(ratios))) for _ in range(DRAWS)]
    lo, hi = (quantile(samples, q) for q in (0.025, 0.975))
    x, y = median(a), median(b)
    return dict(pairs=len(trials), candidate=x, reference=y, ratio=ratio,
                lower=lo, upper=hi, slower=slower, seed=seed, draws=DRAWS,
                observed="win" if x < y else "loss" if x > y else "tie",
                supported=x < y and ratio < 1 and hi < 1,
                regression=ratio > regression_limit and slower * 4 >= len(trials) * 3)
