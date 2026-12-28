//! Sprms for the properties shared by MS-DOC and Kernova.
use super::{
    Error, Result, Writer,
    binary::{Bytes, LIMIT},
};
use kernova_document::{
    Alignment, Color, LineSpacing, NumberFormat, Paragraph, RunProps, Section, SectionStart,
    TableDef, VerticalAlign,
};

pub(super) fn twips(n: f32) -> u16 {
    (n * 20.).round().clamp(0., 31680.) as u16
}
fn signed(n: f32) -> [u8; 2] {
    ((n * 20.).round() as i16).to_le_bytes()
}

impl Writer<'_> {
    fn font_index(&mut self, name: &str) -> Result<u16> {
        if name.contains('\0') || name.encode_utf16().count() > 107 {
            return Err(LIMIT);
        }
        if let Some(i) = self.faces.iter().position(|s| s == name) {
            return Ok(i as u16);
        }
        if self.faces.len() >= 32767 {
            return Err(LIMIT);
        }
        self.faces.push(name.into());
        Ok((self.faces.len() - 1) as u16)
    }

    pub(super) fn character(&mut self, props: &RunProps) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        for (op, flag) in [
            (0x0835, props.bold),
            (0x0836, props.italic),
            (0x0837, props.strikethrough),
            (0x2a3e, props.underline),
        ] {
            if let Some(v) = flag {
                out.property(op, [u8::from(v)]);
            }
        }
        if let Some(extra) = &props.typography {
            if let Some(width) = extra.width {
                out.property(0x4852, width.clamp(1, 600).to_le_bytes());
            }
            if extra.spacing_twips != 0 {
                out.property(0x8840, extra.spacing_twips.clamp(-2000, 2000).to_le_bytes());
            }
            if extra.rise_half_points != 0 {
                out.property(
                    0x4845,
                    extra.rise_half_points.clamp(-3168, 3168).to_le_bytes(),
                );
            }
        }
        if let Some(align) = props.vertical_align {
            out.property(
                0x2a48,
                [match align {
                    VerticalAlign::Baseline => 0,
                    VerticalAlign::Superscript => 1,
                    VerticalAlign::Subscript => 2,
                }],
            );
        }
        if let Some(c) = props.color {
            out.property(0x6870, [c.r, c.g, c.b, 0]);
        }
        if let Some(c) = props.highlight {
            out.property(0x2a0c, [highlight(c)]);
        }
        let size = (props.font_size.unwrap_or(11.) * 2.)
            .round()
            .clamp(2., 1638.) as u16;
        out.property(0x4a43, size.to_le_bytes());
        let latin = self.font_index(props.font_family.as_deref().unwrap_or("Times New Roman"))?;
        let east = self.font_index(props.font_family_east_asia.as_deref().unwrap_or("SimSun"))?;
        for (op, index) in [(0x4a4f, latin), (0x4a50, east), (0x4a51, latin)] {
            out.property(op, index.to_le_bytes());
        }
        Ok(out)
    }

    pub(super) fn paragraph_props(&mut self, p: &Paragraph) -> Result<Vec<u8>> {
        let props = self.doc.effective_paragraph_props(p);
        let mut out = vec![0, 0]; // istd Normal
        if let Some(level) = self.doc.heading_level(p) {
            out.property(0x2640, [level.saturating_sub(1).min(8)]);
        }
        if let Some(align) = props.alignment {
            let value = match align {
                Alignment::Left => 0,
                Alignment::Center => 1,
                Alignment::Right => 2,
                Alignment::Justify => 3,
            };
            out.property(0x2403, [value]);
        }
        for (op, v) in [
            (0x2405, props.keep_lines),
            (0x2406, props.keep_with_next),
            (0x2407, props.page_break_before),
            (0x2431, props.widow_control),
        ] {
            if let Some(v) = v {
                out.property(op, [u8::from(v)]);
            }
        }
        for (op, v) in [
            (0x845e, props.indent_left),
            (0x845d, props.indent_right),
            (0x8460, props.first_line_indent),
        ] {
            if let Some(n) = v {
                out.property(op, signed(n));
            }
        }
        for (op, v) in [(0xa413, props.space_before), (0xa414, props.space_after)] {
            if let Some(n) = v {
                out.property(op, twips(n).to_le_bytes());
            }
        }
        if let Some(spacing) = props.line_spacing {
            let (v, multiple) = match spacing {
                LineSpacing::Exact(n) => (signed(-n), 0),
                LineSpacing::AtLeast(n) => (signed(n), 0),
                LineSpacing::Multiple(n) => (((240. * n).round() as i16).to_le_bytes(), 1),
            };
            out.property(0x6412, [v[0], v[1], multiple, 0]);
        }
        if let Some(list) = p.list {
            let index = self
                .lists
                .iter()
                .position(|id| *id == list.list)
                .unwrap_or_else(|| {
                    self.lists.push(list.list);
                    self.lists.len() - 1
                });
            let id = i16::try_from(index + 1).map_err(|_| LIMIT)?;
            out.property(0x260a, [list.level.min(8)]);
            out.property(0x460b, id.to_le_bytes());
        }
        if p.cell.is_some() {
            out.property(0x2416, [1]);
        }
        Ok(out)
    }

    /// PlfLst (followed by LVLs outside its lcb) and PlfLfo. Each sequence
    /// gets its own override so unrelated numbered lists restart correctly.
    pub(super) fn numbering(&mut self) -> Result<()> {
        if self.lists.is_empty() {
            return Ok(());
        }
        let mut defs = Vec::new();
        let mut levels = Vec::new();
        let mut overrides = Vec::new();
        defs.word(self.lists.len() as u16);
        overrides.long(self.lists.len() as u32);
        for (i, id) in self.lists.iter().enumerate() {
            let list = self.doc.list(*id).ok_or(LIMIT)?;
            let n = i as u32 + 1;
            defs.long(n);
            defs.long(n);
            for _ in 0..9 {
                defs.word(0xfff);
            }
            defs.word(0);
            overrides.long(n);
            overrides.extend([0; 12]);
            for level in 0..9u8 {
                let style = list.level(level);
                let mut props = Vec::new();
                props.property(0x845e, signed(18. * f32::from(level + 1)));
                props.property(0x8460, signed(-18.));
                let mut lvlf = [0u8; 28];
                super::binary::put32(&mut lvlf, 0, style.start);
                lvlf[4] = super::super::records::lists::code(style.format);
                let mut units = Vec::new();
                let mut chars = style.text.chars().peekable();
                let mut marker = 0;
                while let Some(c) = chars.next() {
                    if c == '%'
                        && style.format.is_some()
                        && let Some(d @ '1'..='9') = chars.peek().copied()
                        && marker < 9
                    {
                        chars.next();
                        lvlf[6 + marker] = u8::try_from(units.len() + 1).map_err(|_| LIMIT)?;
                        marker += 1;
                        units.push(u16::from(d as u8 - b'1'));
                    } else {
                        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
                    }
                    if units.len() > 255 {
                        return Err(LIMIT);
                    }
                }
                lvlf[15] = 1;
                lvlf[25] = props.len() as u8;
                levels.extend(lvlf);
                levels.extend(props);
                levels.word(units.len() as u16);
                for unit in units {
                    levels.word(unit);
                }
            }
        }
        for _ in &self.lists {
            overrides.long(u32::MAX);
        }
        self.file.part(73, &defs);
        self.file.table.extend(levels);
        self.file.part(74, &overrides);
        Ok(())
    }
}

fn highlight(c: Color) -> u8 {
    let colors = [
        0x000000u32,
        0x0000ff,
        0x00ffff,
        0x00ff00,
        0xff00ff,
        0xff0000,
        0xffff00,
        0xffffff,
        0x000080,
        0x008080,
        0x008000,
        0x800080,
        0x800000,
        0x808000,
        0x808080,
        0xc0c0c0,
    ];
    let index = colors
        .iter()
        .enumerate()
        .min_by_key(|(_, rgb)| {
            let [_, r, g, b] = rgb.to_be_bytes();
            [c.r.abs_diff(r), c.g.abs_diff(g), c.b.abs_diff(b)]
                .into_iter()
                .map(|v| u32::from(v).pow(2))
                .sum::<u32>()
        })
        .map_or(0, |(i, _)| i);
    (index + 1) as u8
}

pub(super) fn section(s: &Section) -> Vec<u8> {
    let mut out = Vec::new();
    let p = s.page;
    let m = p.margins;
    out.property(
        0x3009,
        [match s.start {
            SectionStart::Continuous => 0,
            SectionStart::NextPage => 2,
            SectionStart::EvenPage => 3,
            SectionStart::OddPage => 4,
        }],
    );
    out.property(0x300a, [u8::from(s.different_first_page)]);
    out.property(0x301d, [u8::from(p.width > p.height)]);
    for (op, num) in [
        (0xb01f, p.width),
        (0xb020, p.height),
        (0xb021, m.left),
        (0xb022, m.right),
        (0x9023, m.top),
        (0x9024, m.bottom),
        (0xb017, m.header),
        (0xb018, m.footer),
    ] {
        out.property(op, twips(num).to_le_bytes());
    }
    if let Some(c) = s.columns.filter(|c| c.width(&p).is_some()) {
        out.property(0x3005, [1]);
        out.property(0x500b, u16::from(c.count - 1).to_le_bytes());
        out.property(0x900c, signed(c.gap));
    }
    if let Some(n) = s.first_page_number {
        out.property(0x3011, [1]);
        out.property(0x501c, (n.min(32767) as u16).to_le_bytes());
    }
    out.property(
        0x300e,
        [match s.page_number_format {
            NumberFormat::UpperRoman => 1,
            NumberFormat::LowerRoman => 2,
            NumberFormat::UpperLetter => 3,
            NumberFormat::LowerLetter => 4,
            NumberFormat::ChineseCounting => 11,
            NumberFormat::ChineseCountingThousand => 37,
            _ => 0,
        }],
    );
    out
}

/// A row mark is its own paragraph. TDefTable is one of the few variable
/// size sprms with a two-byte length which includes one length byte.
pub(super) fn row_props(grid: &TableDef, row: usize) -> Result<Vec<u8>> {
    let mut out = vec![0, 0];
    out.property(0x2416, [1]);
    out.property(0x2417, [1]);
    if grid.rows[row].header {
        out.property(0x3404, [1]);
    }
    if let Some(m) = grid.margin {
        out.property(0x360d, [0]); // both axes relative to margin
        out.property(0x940e, signed(m.x));
        out.property(0x940f, signed(m.y));
    }
    let count = grid.columns.len();
    if count > 63 {
        return Err(Error::WriteDoc(
            "Word 97–2003 表格每行最多有 63 列，请另存为 .docx。",
        ));
    }
    let mut cells = vec![count as u8];
    let mut edge = 0u16;
    cells.word(edge);
    for col in &grid.columns {
        edge = edge
            .checked_add(twips(col.width).max(1))
            .filter(|v| *v <= 32767)
            .ok_or(LIMIT)?;
        cells.word(edge);
    }
    let areas = grid.area_grid();
    for (i, col) in grid.columns.iter().enumerate() {
        let (rows, cols) = areas.area_at(row, i);
        let mut flags = 0x0600u16;
        if cols.len() > 1 {
            flags |= if cols.start == i { 1 } else { 2 };
        }
        if rows.len() > 1 {
            flags |= if rows.start == row { 0x60 } else { 0x20 };
        }
        if grid.margin.is_some() {
            flags |= 0x14;
        }
        cells.word(flags);
        cells.word(twips(col.width));
        for _ in 0..4 {
            cells.long(if grid.borders { 0x0104 } else { 0 });
        }
    }
    out.word(0xd608);
    out.word((cells.len() + 1) as u16);
    out.extend(cells);
    Ok(out)
}
