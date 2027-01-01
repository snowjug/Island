"""Writes risorse/Librerie-LICENZA.txt: the licences of the Rust crates compiled into the program.

    python risorse/licenze.py        (again whenever Cargo.lock changes; the crates must have been downloaded)
"""
import glob, os, re, subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CARGO = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))


def main():
    tree = subprocess.run(["cargo", "tree", "--offline", "--prefix", "none", "--edges", "normal", "--target", "x86_64-pc-windows-msvc", "--format", "{p}|{l}"],
                          cwd=ROOT, capture_output=True, text=True, encoding="utf-8", check=True).stdout
    crates = set()
    for line in tree.splitlines():
        crate, _, licence = line.replace(" (*)", "").partition("|")
        if licence and "liquid-notch" not in crate and "proc-macro" not in crate:
            name, version = crate.split()[:2]
            crates.add((name, version[1:], licence.strip()))
    texts = {}
    for name, version, licence in sorted(crates):
        folder = glob.glob(os.path.join(CARGO, "registry", "src", "*", f"{name}-{version}"))[0]
        files = [f for f in sorted(os.listdir(folder)) if re.match(r"licen[sc]e|copying|copyright", f, re.I)]
        # where there is a choice, MIT; where there isn't, everything the crate carries
        if re.search(r"\bOR\b", licence) and re.search(r"\bMIT\b", licence) and " AND " not in licence:
            files = [f for f in files if re.search(r"mit", f, re.I)]
        if not files:
            raise SystemExit(f"{name} {version}: no licence file")
        text = "\n\n".join(open(os.path.join(folder, f), encoding="utf-8").read().replace("\r\n", "\n").strip() for f in files)
        texts.setdefault(re.sub(r"\s+", " ", text), (text, []))[1].append(f"{name} {version} ({licence})")
    parts = ["Rust libraries compiled into LiquidNotch, with their licences.\n"
             "The program also contains the Rust standard library (MIT OR Apache-2.0), copyright The Rust Project Contributors."]
    parts += [", ".join(who) + "\n\n" + text for text, who in sorted(texts.values(), key=lambda v: v[1][0])]
    with open(os.path.join(ROOT, "risorse", "Librerie-LICENZA.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write(("\n\n" + "-" * 10 + "\n\n").join(parts) + "\n")
    print(len(crates), "crates,", len(texts), "texts")


if __name__ == "__main__":
    main()
