// GGGCLIP_BENCH_ROWS=1000,10000,50000 cargo test --locked --release profile_history -- --ignored --nocapture --test-threads=1
// Synthetic on-disk data only. No native clipboard, network or user database.
use super::*;
use std::{
    io::Cursor,
    time::{Duration, Instant},
};

const SOURCES: [&str; 8] = [
    "微信",
    "钉钉",
    "备忘录",
    "VS Code",
    "Chrome",
    "飞书",
    "Mail",
    "Terminal",
];

// Only the path is indexed. A random temp directory or user name can
// contain the short terms that should produce no matches in this fixture.
const FILES: &str = if cfg!(windows) {
    r"C:\Users\demo\Documents\Projects\archive\2026\meeting-notes\invoices"
} else {
    "/home/demo/Documents/Projects/archive/2026/meeting-notes/invoices"
};

fn draft(i: usize) -> Result<Draft> {
    if i.is_multiple_of(40) {
        let mut out = Cursor::new(Vec::new());
        let color = (i as u32).to_le_bytes();
        let pixels =
            image::RgbImage::from_pixel(64, 64, image::Rgb([color[0], color[1], color[2]]));
        pixels.write_to(&mut out, image::ImageFormat::Png)?;
        return Ok(Draft::image(model::Image {
            data: out.into_inner(),
            width: 64,
            height: 64,
        }));
    }
    match i % 10 {
        0 => Draft::file(&Path::new(FILES).join(format!("发票-{i}.pdf"))),
        1 => Draft::plain(format!("测试结果 项目 {i} 需要周五前复核，联系人 Alex。")),
        2 => Draft::plain(format!("https://example.invalid/review/{i}")),
        3 => Draft::plain(format!(
            "ticket-{i:06} 请检查最新的测试结果，确认 release 没有遗漏。"
        )),
        4 => Draft::plain(format!("#{i:06x}")),
        5 => {
            let mut d = Draft::plain(format!(
                "下周待办 {i} Review the latest changes with the design team."
            ))?;
            d.html = Some(format!("<strong>{}</strong>", d.text));
            d.kind = Kind::Html;
            Ok(d)
        }
        6 => Draft::plain(format!(
            "SELECT * FROM reports WHERE id = {i} ORDER BY created_at DESC;"
        )),
        7 => Draft::plain(format!(
            "报告 {i}\n{}",
            "Review progress and update the project plan. 记录发布版本。\n".repeat(20)
        )),
        _ => Draft::plain(format!("日报 {i} 处理邮件，确认交付日期。")),
    }
}

fn report(rows: usize, name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let ms = |p: usize| times[(times.len() * p).div_ceil(100) - 1].as_secs_f64() * 1e3;
    println!(
        "store,{rows},{name},{},{:.3},{:.3},{:.3}",
        times.len(),
        ms(50),
        ms(95),
        ms(100)
    );
}

fn sample(
    rows: usize,
    name: &str,
    times: usize,
    mut run: impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut samples = Vec::with_capacity(times);
    for _ in 0..times {
        let start = Instant::now();
        run()?;
        samples.push(start.elapsed());
    }
    report(rows, name, samples);
    Ok(())
}

fn checks(rows: usize, db: &Store) -> Result<()> {
    let tail = rows - PAGE_SIZE as usize;
    let page = |label: &str,
                query: &str,
                offset: usize,
                limit: u32,
                sources: &[&str],
                matches: fn(usize) -> bool| {
        let ids = (1..=rows)
            .rev()
            .filter(|&i| matches(i))
            .skip(offset)
            .map(|i| i as i64)
            .take(limit as usize + 1)
            .collect::<Vec<_>>();
        sample(rows, label, 30, || {
            let filter = Filter {
                query: query.to_owned(),
                offset: offset as u32,
                limit: Some(limit),
                source_ids: sources.iter().map(|s| (*s).into()).collect(),
                ..Default::default()
            };
            let page = db.page_latest(filter, false, true, "", &[], Store::begin_query())?;
            assert!(
                page.clips
                    .iter()
                    .map(|c| c.id)
                    .eq(ids.iter().copied().take(limit as usize)),
                "{label}"
            );
            assert_eq!(page.more, ids.len() > limit as usize, "{label}");
            Ok(())
        })
    };
    page("first50", "", 0, 50, &[], |_| true)?;
    page("last50", "", tail, 50, &[], |_| true)?;
    page("refresh1000", "", 0, 1000, &[], |_| true)?;
    page("two_sources", "", 0, 50, &SOURCES[..2], |i| i % 8 < 2)?;
    page("short_zh", "测试", 0, 50, &[], |i| {
        matches!(i % 10, 1 | 3)
    })?;
    page("phrase_zh", "测试结果", 0, 50, &[], |i| {
        matches!(i % 10, 1 | 3)
    })?;
    page("rare", "Ticket-000003", 0, 50, &[], |i| i == 3)?;
    page("missing", "不存在的关键词", 0, 50, &[], |_| false)?;
    page("missing_one_zh", "麒", 0, 50, &[], |_| false)?;
    page("missing_two_en", "xq", 0, 50, &[], |_| false)?;
    sample(rows, "sources", 30, || {
        assert_eq!(db.sources(0)?.len(), SOURCES.len());
        Ok(())
    })?;
    sample(rows, "index_progress", 10, || {
        assert_eq!(
            db.index_progress()?,
            (0, (rows / 40) as u64, 0, rows as u64)
        );
        Ok(())
    })?;
    Ok(())
}

fn backup(rows: usize, db: &Store, dir: &Path) -> Result<()> {
    let file = dir.join("profile.gggclipbackup");
    sample(rows, "export", 3, || db.export(&file))?;
    let mut times = Vec::new();
    let work = tempfile::tempdir_in(dir)?;
    for i in 0..3 {
        let mut restored = Store::open(&work.path().join(format!("{i}.db")))?;
        let start = Instant::now();
        let result = restored.import(&file)?;
        times.push(start.elapsed());
        assert_eq!(result, (rows, 0));
        assert_eq!(restored.sources(0)?.len(), SOURCES.len());
        assert_eq!(search(&restored, "Ticket-000003", true).clips.len(), 1);
        if i == 2 {
            assert_eq!(restored.import(&file)?, (0, 0));
            let ids: Vec<_> = (1..=20).collect();
            sample(rows, "read20", 30, || {
                assert_eq!(crate::selection::read(&restored, &ids)?.len(), ids.len());
                Ok(())
            })?;
            let batch_ids: Vec<i64> = (1..=400).collect();
            let mut batches = batch_ids.as_chunks::<20>().0.iter().rev();
            sample(rows, "delete20", 20, || {
                assert_eq!(
                    restored.selection_action(batches.next().unwrap(), "delete", None)?,
                    20
                );
                Ok(())
            })?;
            assert!(restored.existing_selection(&ids)?.is_empty());
            assert!(search(&restored, "Ticket-000003", true).clips.is_empty());
            assert_eq!(restored.index_progress()?.3, (rows - 400) as u64);
        }
    }
    report(rows, "import", times);
    Ok(())
}

#[test]
#[ignore = "requires GGGCLIP_BENCH_ROWS and a dedicated release test process"]
fn profile_history() -> Result<()> {
    let Ok(spec) = std::env::var("GGGCLIP_BENCH_ROWS") else {
        return Ok(());
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bench.db");
    let mut previous = 0;
    println!("\nstore,rows,operation,samples,p50_ms,p95_ms,max_ms");
    for size in spec.split(',') {
        let rows: usize = size.trim().parse()?;
        ensure!(
            (1000..=100_000).contains(&rows) && rows > previous,
            "use increasing sizes between 1000 and 100000"
        );
        let mut db = Store::open(&path)?;
        let mut samples = Vec::with_capacity(rows - previous);
        for i in previous + 1..=rows {
            let d = draft(i)?;
            let start = Instant::now();
            let id = db.capture(&d, Some(SOURCES[i % SOURCES.len()]))?;
            samples.push(start.elapsed());
            assert_eq!(id, i as i64);
        }
        report(rows, "capture", samples);
        previous = rows;
        drop(db);
        println!("size,{rows},database_bytes,{}", path.metadata()?.len());
        sample(rows, "reopen", 20, || {
            drop(Store::open(&path)?);
            Ok(())
        })?;
        let db = Store::open(&path)?;
        checks(rows, &db)?;
        backup(rows, &db, dir.path())?;
    }
    Ok(())
}
