#!/usr/bin/env python3
"""Reference values for the special functions behind the statistical ones.

    python3 tools/excel-answers/special_points.py [seed [count]] > points.tsv

Writes `crates/kernova-sheet/src/formula/functions/special/points.tsv`, or
with other seeds and counts other points to try: name the file in
KERNOVA_POINTS when running the test `right_to_thirteen_digits`. Needs
mpmath. Every tail is added up from its power series, whose terms are all
positive, with as many digits as it takes for the other tail to have 40.
"""

import math
import random
import sys

import mpmath as mp
from mpmath import mpf

SMALLEST = mpf("1e-307")


def precise(f):
    """A pair of tails with 40 digits each, from one that takes a precision."""
    for digits in (60, 400):
        with mp.workdps(digits):
            lower = f()
            upper = 1 - lower
            if min(lower, upper) > mpf(10) ** (40 - digits):
                break
    return lower, upper


def series(ratio, limit=3_000_000):
    """1 + r(1) + r(1) r(2) + …"""
    term = total = mpf(1)
    small = mpf(10) ** (-mp.mp.dps)
    n = 0
    while term > total * small:
        n += 1
        term *= ratio(n)
        total += term
        if n > limit:
            raise ValueError("too slow")
    return total


def gamma_weight(a, x):
    a, x = mpf(a), mpf(x)
    return mp.exp(a * mp.log(x) - x - mp.loggamma(a + 1))


def gamma_parts(a, x):
    a, x = mpf(a), mpf(x)
    return precise(lambda: gamma_weight(a, x) * series(lambda n: x / (a + n)))


def beta_weight(a, b, x):
    """x^a (1-x)^b / (a B(a,b))"""
    a, b = mpf(a), mpf(b)
    return mp.exp(
        a * mp.log(x) + b * mp.log(1 - x)
        + mp.loggamma(a + b) - mp.loggamma(a + 1) - mp.loggamma(b)
    )


def beta_parts(a, b, num, den):
    a, b = mpf(a), mpf(b)

    def lower(a, b, num, den):
        x = mpf(num) / mpf(den)
        return beta_weight(a, b, x) * series(lambda n: (a + b + n - 1) / (a + n) * x)

    if num / den <= 0.5:
        return precise(lambda: lower(a, b, num, den))
    return precise(lambda: lower(b, a, mpf(den) - mpf(num), den))[::-1]


def show(value):
    return mp.nstr(mpf(value), 25, min_fixed=0, max_fixed=0) if value else "0"


def line(name, given, wanted):
    if any(abs(w) < SMALLEST for w in wanted):
        return
    given = "\t".join(repr(float(g)) for g in given)
    print(f"{name}\t{given}\t=\t" + "\t".join(show(w) for w in wanted))


def parts(pair):
    return [float(p) for p in pair]


def any_size(low=-6, high=7):
    kind = random.random()
    if kind < 0.25:
        return random.choice([0.5, 1, 1.5, 2, 2.5, 3, 5, 10, 15, 30, 50, 100, 500])
    if kind < 0.3:
        return 10.0 ** random.randint(low, high)
    return 10 ** random.uniform(low, high)


def spread():
    """How many standard deviations out: mostly near, at times far."""
    return random.choice([1, 1, 3, 8, 30]) * random.uniform(-1, 1)


def gammas(count):
    done = 0
    while done < count:
        a = any_size()
        if a > 5:
            x = a * max(1 + spread() / (3 * math.sqrt(a)), 0.05) ** 3
        else:
            x = 10 ** random.uniform(-8, 2.8) if random.random() < 0.6 else a * random.uniform(0.3, 4)
        e = a * math.log(a / x) + x - a
        if e > 690 or x <= 0:
            continue
        lower, upper = gamma_parts(a, x)
        if min(lower, upper) < SMALLEST:
            continue
        done += 1
        line("gamma", [a, x], [lower, upper])
        line("poisson", [a, x], [gamma_weight(a, x)])
        # The answer for the parts rounded is a little off `x`.
        given = parts((lower, upper))
        slope = gamma_weight(a, x) * a / mpf(x)
        exact = min((lower, given[0], 1), (upper, given[1], -1))
        step = exact[2] * (mpf(exact[1]) - exact[0]) / slope
        # Where the answer hangs on more digits of the part than it has, no
        # one can give them.
        if exact[1] / slope < 100 * x:
            line("gamma inverse", [a, *given], [mpf(x) + step])


def betas(count):
    done = 0
    while done < count:
        a, b = any_size(), any_size()
        if random.random() < 0.2:
            b = random.choice([0.5, 1, a])
        mean = a / (a + b)
        if min(a, b) > 3:
            odds = a / b * math.exp(spread() * math.sqrt(1 / a + 1 / b))
        elif random.random() < 0.5:
            odds = 10 ** random.uniform(-7, 7)
        else:
            odds = a / b * 10 ** random.uniform(-1.5, 1.5)
        # The point is given as a part of a sum, as for the t and F
        # distributions.
        num, den = odds, 1 + odds
        if odds > 1:
            num, den = 1.0, 1 + 1 / odds
        if num >= den or num <= 0:
            continue
        x, y = mpf(num) / mpf(den), (mpf(den) - mpf(num)) / mpf(den)
        e = -(a * mp.log(x / mean) + b * mp.log(y / (b / (a + b))))
        if e > 690:
            continue
        try:
            lower, upper = beta_parts(a, b, num, den)
        except ValueError:
            continue
        if min(lower, upper) < SMALLEST:
            continue
        done += 1
        line("beta", [a, b, num, den], [lower, upper])
        given = parts((lower, upper))
        with mp.workdps(60):
            slope = beta_weight(a, b, x) * a
            exact = min((lower, given[0], 1), (upper, given[1], -1))
            step = exact[2] * (mpf(exact[1]) - exact[0]) / slope
            if exact[1] / slope < 100:
                line("beta inverse", [a, b, *given], [x / y * mp.exp(step)])
            single = float(num / den)
            if 0 < single < 1:
                exact = mpf(single)
                line("beta density", [a, b, single],
                     [beta_weight(a, b, exact) * a / exact / (1 - exact)])


def normals(count):
    for i in range(count):
        z = random.uniform(-37, 37) if i % 2 else random.uniform(-4, 4)
        if i % 10 == 0:
            z = 10 ** random.uniform(-12, 0)
        with mp.workdps(700):
            lower, upper = mp.erfc(-mpf(z) / mp.sqrt(2)) / 2, mp.erfc(mpf(z) / mp.sqrt(2)) / 2
        line("normal", [z], [lower, upper])
        given = parts((lower, upper))
        exact = min((lower, given[0], 1), (upper, given[1], -1))
        slope = mp.npdf(mpf(z))
        line("normal inverse", given, [mpf(z) + exact[2] * (mpf(exact[1]) - exact[0]) / slope])


def binomials(count):
    done = 0
    while done < count:
        n = round(10 ** random.uniform(0, 7))
        p = random.choice([0.5, 0.1, random.random(), 10 ** random.uniform(-7, 0)])
        k = round(n * p + spread() * math.sqrt(n * p * (1 - p)))
        if not 0 <= k <= n or p >= 1:
            continue
        with mp.workdps(60):
            exact = mp.exp(
                mp.loggamma(n + 1) - mp.loggamma(k + 1) - mp.loggamma(n - k + 1)
                + k * mp.log(p) + (n - k) * mp.log(1 - mpf(p))
            )
            if exact < SMALLEST:
                continue
            line("binomial", [k, n, p], [exact])
        done += 1
        if k < n:
            with mp.workdps(60):
                upper, lower = beta_parts_exact(k + 1, n - k, p)
            line("binomial tails", [k, n, p], [lower, upper])
        to = min(n, k + random.choice([0, 3, 40, 499, 501, 2000]))
        if n < 100_000:
            with mp.workdps(60):
                total = term = exact
                for i in range(k, to):
                    term *= mpf(n - i) / (i + 1) * mpf(p) / (1 - mpf(p))
                    total += term
            line("binomial between", [k, to, n, p], [total])


def beta_parts_exact(a, b, p):
    p = mpf(p)

    def lower(a, b, x):
        return beta_weight(a, b, x) * series(lambda n: (mpf(a) + b + n - 1) / (mpf(a) + n) * x)

    if p <= 0.5:
        return precise(lambda: lower(a, b, p))
    return precise(lambda: lower(b, a, 1 - p))[::-1]


def binomial_inverses(count):
    for _ in range(count):
        n = round(10 ** random.uniform(0, 7))
        p = random.choice([0.5, 0.1, random.random(), 10 ** random.uniform(-5, 0)])
        alpha = random.choice([0.001, 0.05, 0.5, 0.95, 0.999, random.random(), 1e-12])
        mean, sd = n * p, math.sqrt(n * p * (1 - p))
        k = round(min(max(mean + sd * float(mp.sqrt(2) * mp.erfinv(2 * mpf(alpha) - 1)), 0), n))

        def below(k):
            if k < 0:
                return mpf(0)
            # A hair more, as the sum of a chance of 1/2 may be a hair less.
            return mpf(1) if k >= n else beta_parts_exact(k + 1, n - k, p)[1] + mpf("1e-40")

        while below(k) >= alpha:
            k -= 1
        while below(k) < alpha:
            k += 1
        line("binomial inverse", [n, p, alpha], [k]) if k else None


def hypergeometrics(count):
    done = 0
    while done < count:
        population = round(10 ** random.uniform(0.5, 9))
        sample = random.randint(1, population)
        successes = random.randint(1, population)
        if random.random() < 0.4:
            sample = random.randint(1, min(population, 1000))
        mean = sample * successes / population
        var = mean * (1 - successes / population) * (population - sample) / max(population - 1, 1)
        least, most = max(0, sample + successes - population), min(sample, successes)
        k = round(mean + spread() * math.sqrt(var))
        if not least <= k <= most:
            continue

        def ways(n, k):
            return mp.loggamma(n + 1) - mp.loggamma(k + 1) - mp.loggamma(n - k + 1)

        with mp.workdps(60):
            first = mp.exp(
                ways(successes, k) + ways(population - successes, sample - k)
                - ways(population, sample)
            )
            if first < SMALLEST:
                continue
            term = total = mpf(1)
            i = k
            if k <= mean:
                while i > least and term > total * mpf("1e-40"):
                    term *= mpf(i) / (successes - i + 1) * (population - successes - sample + i) / (sample - i + 1)
                    i -= 1
                    total += term
                tail = first * total
            else:
                total = mpf(0)
                while i < most and (term > total * mpf("1e-40")):
                    term *= mpf(successes - i) / (i + 1) * (sample - i) / (population - successes - sample + i + 1)
                    i += 1
                    total += term
                tail = 1 - first * total
        done += 1
        line("hypergeometric", [k, sample, successes, population], [first, tail])


def main():
    seed = int(sys.argv[1]) if len(sys.argv) > 1 else 1
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 60
    random.seed(seed)
    mp.mp.dps = 50
    print("# Written by tools/excel-answers/special_points.py")
    gammas(count)
    betas(2 * count)
    normals(count // 2)
    binomials(count)
    binomial_inverses(count // 3)
    hypergeometrics(count // 2)


if __name__ == "__main__":
    main()
