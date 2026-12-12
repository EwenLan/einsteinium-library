use rust_xlsxwriter::{Format, Workbook, XlsxError};
use thiserror::Error;

use elib_domain::Book;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("生成 Excel 失败: {0}")]
    Xlsx(String),
}

impl From<XlsxError> for ExportError {
    fn from(error: XlsxError) -> Self {
        Self::Xlsx(error.to_string())
    }
}

const EXPORT_HEADERS: [&str; 16] = [
    "ISBN",
    "题名",
    "副题名",
    "作者",
    "类型标签",
    "出版社",
    "出版年",
    "页数",
    "价格",
    "馆藏数量",
    "可借数量",
    "借出数量",
    "保留数量",
    "状态",
    "来源",
    "录入时间",
];
const COL_ISBN: u16 = 0;
const COL_TITLE: u16 = 1;
const COL_SUBTITLE: u16 = 2;
const COL_AUTHORS: u16 = 3;
const COL_TAGS: u16 = 4;
const COL_PUBLISHER: u16 = 5;
const COL_YEAR: u16 = 6;
const COL_PAGES: u16 = 7;
const COL_PRICE: u16 = 8;
const COL_TOTAL: u16 = 9;
const COL_AVAILABLE: u16 = 10;
const COL_BORROWED: u16 = 11;
const COL_RESERVED: u16 = 12;
const COL_STATUS: u16 = 13;
const COL_SOURCE: u16 = 14;
const COL_CREATED_AT: u16 = 15;
const COLUMN_WIDTHS: &[(u16, f64)] = &[(0, 16.0), (1, 36.0), (3, 28.0), (4, 24.0), (15, 24.0)];

/// 生成全量馆藏书目 Excel。工作表列固定，字段与导出说明保持一致。
pub fn books_to_xlsx(books: &[Book]) -> Result<Vec<u8>, ExportError> {
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("馆藏书目")?;
    write_headers(sheet)?;
    for (index, book) in books.iter().enumerate() {
        write_book_row(sheet, (index + 1) as u32, book)?;
    }
    for (column, width) in COLUMN_WIDTHS {
        sheet.set_column_width(*column, *width)?;
    }
    Ok(workbook.save_to_buffer()?)
}

fn write_headers(sheet: &mut rust_xlsxwriter::Worksheet) -> Result<(), ExportError> {
    let header = Format::new()
        .set_bold()
        .set_background_color("#1F6F5C")
        .set_font_color("#FFFFFF");
    for (column, title) in EXPORT_HEADERS.iter().enumerate() {
        sheet.write_string_with_format(0, column as u16, *title, &header)?;
    }
    Ok(())
}

fn write_book_row(
    sheet: &mut rust_xlsxwriter::Worksheet,
    row: u32,
    book: &Book,
) -> Result<(), ExportError> {
    sheet.write_string(row, COL_ISBN, &book.isbn13)?;
    sheet.write_string(row, COL_TITLE, &book.title)?;
    sheet.write_string(row, COL_SUBTITLE, book.subtitle.as_deref().unwrap_or(""))?;
    sheet.write_string(row, COL_AUTHORS, book.authors.join(" / "))?;
    sheet.write_string(row, COL_TAGS, book.tags.join("、"))?;
    sheet.write_string(row, COL_PUBLISHER, book.publisher.as_deref().unwrap_or(""))?;
    write_optional_number(sheet, row, COL_YEAR, book.published_year.map(f64::from))?;
    write_optional_number(sheet, row, COL_PAGES, book.pages.map(f64::from))?;
    sheet.write_string(row, COL_PRICE, book.price.as_deref().unwrap_or(""))?;
    sheet.write_number(row, COL_TOTAL, book.total_copies as f64)?;
    sheet.write_number(row, COL_AVAILABLE, book.available_copies as f64)?;
    sheet.write_number(row, COL_BORROWED, book.borrowed_copies as f64)?;
    sheet.write_number(row, COL_RESERVED, book.reserved_copies as f64)?;
    sheet.write_string(row, COL_STATUS, book.status.as_str())?;
    sheet.write_string(row, COL_SOURCE, &book.source)?;
    sheet.write_string(row, COL_CREATED_AT, &book.created_at)?;
    Ok(())
}

fn write_optional_number(
    sheet: &mut rust_xlsxwriter::Worksheet,
    row: u32,
    column: u16,
    value: Option<f64>,
) -> Result<(), ExportError> {
    match value {
        Some(number) => {
            sheet.write_number(row, column, number)?;
        }
        None => {
            sheet.write_string(row, column, "")?;
        }
    }
    Ok(())
}
