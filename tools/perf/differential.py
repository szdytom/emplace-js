"""Check generated loop bodies against Node and both release shells."""

import argparse
from pathlib import Path
import random
import tempfile
from itertools import zip_longest

from compare import run


def expression(rng, depth):
    if not depth:
        return rng.choice(
            "x y z -0 (x++) (--y) i (p.a) (q.b) (p.a=3) (x=4) (x=y) "
            "(q.a=p.b) (z++) (-7.3) (0/0) (1/0) 0.5 32 1e26 true null".split()
        )
    left = expression(rng, depth - 1)
    op = rng.choice("+ - / * % | ^ << >> >>> & < >= === !==".split())
    return f"({left} {op} {expression(rng, depth - 1)})"


def case(rng, index):
    def assignment():
        target = rng.choice("x y z p.a q.b".split())
        op = rng.choice("= += -= *= ^=".split())
        return f"{target}{op}{expression(rng, rng.randint(0, 2))};"

    x, y = rng.randint(-800, 900), rng.randint(100, 600)
    body = "".join(assignment() for _ in range(rng.randint(1, 3)))
    if index % 3 == 0:
        body = f"if (i < 21) {{{body}}} else {{{assignment()}}}"
    return (
        f"function t{index}() {{let x={x}, y={y}, z=2;const p={{a:2,b:3}}, q=p; "
        f"for(let i=0;i<47;i++){{{body}}} return [x,y,z,p.a,q.b,1/x,1/y];}} "
        f"console.log(JSON.stringify(t{index}()));\n"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--seed", type=int, default=20261220)
    args = parser.parse_args()
    rng = random.Random(args.seed)
    with tempfile.TemporaryDirectory() as directory:
        module = Path(directory) / "loops.mjs"
        for start in range(0, 800, 25):
            cases = [case(rng, start + i) for i in range(25)]
            module.write_text("".join(cases))
            engines = ["node", args.base.resolve(), args.candidate.resolve()]
            outputs = [run(engine, module)[0] for engine in engines]
            if len(set(outputs)) != 1:
                lines = [out.splitlines(keepends=True) for out in outputs]
                for i, triple in enumerate(zip_longest(*lines)):
                    if len(set(triple)) != 1:
                        raise RuntimeError(
                            f"seed {args.seed} case {start + i}\n"
                            f"{cases[i]}Node, base, candidate: {triple!r}"
                        )
    print(f"800 cases matched Node with seed {args.seed}")


if __name__ == "__main__":
    main()
