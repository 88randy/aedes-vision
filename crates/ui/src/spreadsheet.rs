//! Reads points from Excel, LibreOffice or CSV. It runs in the browser, so the server never opens files.

use std::io::Cursor;

use aedes_domain::points::RawPoint;
use calamine::{Data, Reader, open_workbook_auto_from_rs};

/// A point and its row in the file, as the person sees it.
pub type Row = (usize, RawPoint);

pub fn read(bytes: Vec<u8>) -> Result<Vec<Row>, &'static str> {
    let is_workbook = bytes.starts_with(b"PK") || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
    points(if is_workbook { workbook(bytes)? } else { csv(&bytes)? })
}

type Cells = Vec<(usize, Vec<String>)>;

fn workbook(bytes: Vec<u8>) -> Result<Cells, &'static str> {
    let mut book = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|_| "unreadable_file")?;
    let range = book.worksheet_range_at(0).ok_or("empty_file")?.map_err(|_| "unreadable_file")?;
    let first = range.start().map_or(0, |(row, _)| row as usize);
    let text = |cell: &Data| match cell {
        Data::Float(number) => number.to_string(),
        other => other.to_string(),
    };
    Ok(range.rows().enumerate().map(|(i, row)| (first + i + 1, row.iter().map(text).collect())).collect())
}

fn csv(bytes: &[u8]) -> Result<Cells, &'static str> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
        // Excel in Spanish saves CSV as Windows-1252, which matches Latin-1 for letters.
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    // The reader counts one line less when lines end the Windows way.
    let text = text.replace("\r\n", "\n");
    let header = text.lines().next().unwrap_or_default();
    let delimiter = *b";\t,".iter().max_by_key(|d| header.bytes().filter(|b| b == *d).count()).unwrap_or(&b',');
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes())
        .records()
        .map(|record| {
            let record = record.map_err(|_| "unreadable_file")?;
            let line = record.position().map_or(0, |p| p.line() as usize);
            Ok((line, record.iter().map(str::to_owned).collect()))
        })
        .collect()
}

fn points(cells: Cells) -> Result<Vec<Row>, &'static str> {
    let mut rows = cells.into_iter().filter(|(_, row)| row.iter().any(|cell| !cell.trim().is_empty()));
    let (_, header) = rows.next().ok_or("empty_file")?;
    let header: Vec<String> = header.iter().map(|h| plain(h)).collect();
    // Clearer names first: a file can have both an id of its own and the code of the ovitrap.
    let column = |names: &[&str]| names.iter().find_map(|name| header.iter().position(|h| h == name));
    let code = column(&["codigo", "clave", "code", "id", "folio"]).ok_or("missing_columns")?;
    let name = column(&["nombre", "name", "direccion", "domicilio", "referencia"]).ok_or("missing_columns")?;
    let latitude = column(&["latitud", "latitude", "lat", "y"]).ok_or("missing_columns")?;
    let longitude = column(&["longitud", "longitude", "lon", "lng", "long", "x"]).ok_or("missing_columns")?;
    let rows: Vec<Row> = rows
        .map(|(line, row)| {
            let cell = |index: usize| row.get(index).map(|c| c.trim().to_owned()).unwrap_or_default();
            (
                line,
                RawPoint { code: cell(code), name: cell(name), latitude: cell(latitude), longitude: cell(longitude) },
            )
        })
        .collect();
    if rows.is_empty() { Err("empty_file") } else { Ok(rows) }
}

/// Lowercase and without accents, to compare headers.
fn plain(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' => 'u',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(code: &str, name: &str, latitude: &str, longitude: &str) -> RawPoint {
        RawPoint { code: code.into(), name: name.into(), latitude: latitude.into(), longitude: longitude.into() }
    }

    #[test]
    fn csv_from_spanish_excel_is_read() {
        // Semicolons, decimal commas, accents in Windows-1252, extra columns and an empty line.
        let file = b"C\xF3digo;Colonia;Nombre;Latitud;Longitud\r\nP-1;Centro;Jard\xEDn;19,43;-99,13\r\n;;;;\r\nP-2;;Caf\xE9;19,44;-99,14\r\n";
        let expected =
            vec![(2, point("P-1", "Jardín", "19,43", "-99,13")), (4, point("P-2", "Café", "19,44", "-99,14"))];
        assert_eq!(read(file.to_vec()), Ok(expected));
    }

    #[test]
    fn the_clearest_column_wins() {
        let file = b"id,codigo,direccion,nombre,x,y,latitud,longitud\n1,OV-77,Calle 5,Casa,0,0,19.4,-99.1\n";
        assert_eq!(read(file.to_vec()), Ok(vec![(2, point("OV-77", "Casa", "19.4", "-99.1"))]));
    }

    #[test]
    fn the_templates_are_valid() {
        for file in
            [&include_bytes!("../assets/plantilla-puntos.csv")[..], include_bytes!("../assets/points-template.csv")]
        {
            let rows = read(file.to_vec()).unwrap_or_default();
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|(_, row)| row.clean().is_ok()));
        }
    }

    #[test]
    fn problems_are_named() {
        assert_eq!(read(Vec::new()), Err("empty_file"));
        assert_eq!(read(b"codigo,nombre,latitud,longitud\n".to_vec()), Err("empty_file"));
        assert_eq!(read(b"a,b\n1,2\n".to_vec()), Err("missing_columns"));
        assert_eq!(read(b"PK broken".to_vec()), Err("unreadable_file"));
    }
}
