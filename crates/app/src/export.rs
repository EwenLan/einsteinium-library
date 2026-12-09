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

/// 生成全量馆藏书目 Excel。工作表列固定，字段与导出说明保持一致。
pub fn books_to_xlsx(books: &[Book]) -> Result<Vec<u8>, ExportError> {
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("馆藏书目")?;

    let header = Format::new()
        .set_bold()
        .set_background_color("#1F6F5C")
        .set_font_color("#FFFFFF");
    let headers = [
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
    for (column, title) in headers.iter().enumerate() {
        sheet.write_string_with_format(0, column as u16, *title, &header)?;
    }

    for (index, book) in books.iter().enumerate() {
        let row = (index + 1) as u32;
        sheet.write_string(row, 0, &book.isbn13)?;
        sheet.write_string(row, 1, &book.title)?;
        sheet.write_string(row, 2, book.subtitle.as_deref().unwrap_or(""))?;
        sheet.write_string(row, 3, book.authors.join(" / "))?;
        sheet.write_string(row, 4, book.tags.join("、"))?;
        sheet.write_string(row, 5, book.publisher.as_deref().unwrap_or(""))?;
        if let Some(year) = book.published_year {
            sheet.write_number(row, 6, f64::from(year))?;
        } else {
            sheet.write_string(row, 6, "")?;
        }
        if let Some(pages) = book.pages {
            sheet.write_number(row, 7, f64::from(pages))?;
        } else {
            sheet.write_string(row, 7, "")?;
        }
        sheet.write_string(row, 8, book.price.as_deref().unwrap_or(""))?;
        sheet.write_number(row, 9, book.total_copies as f64)?;
        sheet.write_number(row, 10, book.available_copies as f64)?;
        sheet.write_number(row, 11, book.borrowed_copies as f64)?;
        sheet.write_number(row, 12, book.reserved_copies as f64)?;
        sheet.write_string(row, 13, book.status.as_str())?;
        sheet.write_string(row, 14, &book.source)?;
        sheet.write_string(row, 15, &book.created_at)?;
    }

    for (column, width) in [(0, 16.0), (1, 36.0), (3, 28.0), (4, 24.0), (15, 24.0)] {
        sheet.set_column_width(column, width)?;
    }

    Ok(workbook.save_to_buffer()?)
}
