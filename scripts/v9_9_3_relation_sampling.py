"""Offline source-diversity ablation for class-balanced relation training."""
from collections import Counter

import numpy as np


FLIP_SOURCE = "v96_dec_flip_con"


def sample_class(rng, sources, count, max_flip_fraction=None):
    """Keep uniform sampling by default; optionally cap synthetic flip draws."""
    if count < 1 or not sources:
        raise ValueError("Nonempty source inventory and positive batch required")
    if max_flip_fraction is None:
        return rng.integers(0, len(sources), count)
    if not 0 <= max_flip_fraction <= 1:
        raise ValueError("Invalid flip cap")
    flip = np.asarray([i for i, source in enumerate(sources) if source == FLIP_SOURCE], dtype=np.int64)
    other = np.asarray([i for i, source in enumerate(sources) if source != FLIP_SOURCE], dtype=np.int64)
    if not len(flip):
        return rng.integers(0, len(sources), count)
    # Cap rather than force synthetic examples when they are already rare.
    proposed = rng.integers(0, len(sources), count)
    positions = np.flatnonzero(np.isin(proposed, flip))
    excess = len(positions) - int(count * max_flip_fraction)
    if excess > 0:
        if not len(other):
            raise ValueError("Cannot meet flip cap without alternative supervision")
        replace = rng.choice(positions, size=excess, replace=False)
        proposed[replace] = rng.choice(other, size=excess, replace=True)
    return proposed


def sampled_sources(sources, indices):
    return Counter(sources[int(i)] for i in indices)
