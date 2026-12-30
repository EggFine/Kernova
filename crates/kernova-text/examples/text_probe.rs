//! Reproducible headless measurements; timings exclude GPUI and disk caches.
use kernova_text::{Encoding, Language, Original, analyze, page};
use std::{fs::File, hint::black_box, time::Instant};
fn main() {
    for n in [10 * 1024, 1024 * 1024, 10 * 1024 * 1024] {
        let message = "中文测试 Kernova 🙂 ".repeat(14);
        for lang in [Language::Json, Language::Yaml, Language::Markdown] {
            let row = match lang {
                Language::Json => format!("  \"{message}\",\n"),
                Language::Yaml => format!("- \"{message}\"\n"),
                _ => format!("## 标题\n\n{message}\n\n"),
            };
            let mut text = row.repeat(n / row.len());
            if lang == Language::Json {
                text = format!("[\n{}\n]\n", text.trim_end().trim_end_matches(','))
            }
            for pass in 1..=3 {
                let now = Instant::now();
                let doc = Original::read(text.as_bytes(), None);
                let decoded = now.elapsed();
                let index = analyze(lang, &doc.text, true);
                let indexed = now.elapsed() - decoded;
                let b = doc.bytes(&doc.text, Encoding::Utf8, None).unwrap();
                assert_eq!(black_box(&b), text.as_bytes());
                assert!(!index.blocked, "{:?}", index.issues);
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    lang.label(),
                    text.len(),
                    pass,
                    decoded.as_micros(),
                    indexed.as_micros(),
                    (now.elapsed() - decoded - indexed).as_micros(),
                    index.entries.len()
                );
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    for bytes in [100u64 << 20, 1 << 30] {
        let path = dir.path().join("sparse.log");
        let f = File::create(&path).unwrap();
        f.set_len(bytes).unwrap();
        drop(f);
        for pass in 1..=3 {
            let now = Instant::now();
            let (_, p) = page(&path, 0, None).unwrap();
            println!(
                "page\t{bytes}\t{pass}\t{}\t{}",
                now.elapsed().as_micros(),
                p.end
            );
        }
    }
}
