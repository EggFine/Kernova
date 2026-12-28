"""Repeatable end-to-end test using synthetic data. Requires PyMuPDF and a display."""
import argparse
import pathlib
import re
import subprocess
import tempfile
import time

import fitz


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=pathlib.Path)
    parser.add_argument("--count", type=int, default=5000)
    args = parser.parse_args()
    exe = args.binary.resolve()

    def run(command, src, dst):
        start = time.monotonic()
        subprocess.run([exe, command, src, dst], check=True, timeout=300)
        assert dst.stat().st_size, dst
        print(f"{src.name} -> {dst.name}  {time.monotonic() - start:.2f}s", flush=True)
        return dst

    with tempfile.TemporaryDirectory() as temp:
        base = pathlib.Path(temp)
        current = base / "source.md"
        tags = [f"K{n:06d}" for n in range(args.count)]
        current.write_text("\n\n".join(
            f"{tag}  图文排版与数据复核  **本期进展**  Test repeated saves and pagination."
            for tag in tags), encoding="utf-8")
        for n in range(1, 4):
            native = run("convert", current, base / f"{n}.knd")
            current = run("convert", native, base / f"{n}.docx")
            text = run("convert", current, base / f"{n}.md").read_text(encoding="utf-8")
            assert re.findall(r"K\d{6}", text) == tags, n
        pdf = run("export-pdf", current, base / "result.pdf")
        with fitz.open(pdf) as output:
            assert len(output) > 0
            body = "".join(page.get_text() for page in output)
            assert re.findall(r"K\d{6}", body) == tags, "page sequence or missing text"
            print(f"Verified {len(tags)} paragraphs on {len(output)} pages")


if __name__ == "__main__":
    main()
