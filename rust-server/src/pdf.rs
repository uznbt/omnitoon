use std::io::Cursor;

use image::GenericImageView;
use image::codecs::jpeg::JpegEncoder;

fn begin_object(out: &mut Vec<u8>, offsets: &mut [usize], id: usize) {
    offsets[id] = out.len();
    out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
}

fn end_object(out: &mut Vec<u8>) {
    out.extend_from_slice(b"endobj\n");
}

pub fn build_pdf_from_images(images: Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut pages: Vec<(Vec<u8>, u32, u32)> = Vec::new();

    for bytes in images {
        let mut image = match image::load_from_memory(&bytes) {
            Ok(image) => image,
            Err(_) => continue,
        };
        if image.width() > 1600 {
            let scale = 1600.0 / image.width() as f32;
            let height = (image.height() as f32 * scale).max(1.0) as u32;
            image = image::DynamicImage::ImageRgb8(image::imageops::resize(
                &image.to_rgb8(),
                1600,
                height,
                image::imageops::FilterType::Lanczos3,
            ));
        }
        let (width, height) = image.dimensions();
        let rgb = image.to_rgb8();
        let mut jpeg: Vec<u8> = Vec::new();
        {
            let mut cursor = Cursor::new(&mut jpeg);
            let mut encoder = JpegEncoder::new_with_quality(&mut cursor, 82);
            encoder
                .encode(rgb.as_raw(), width, height, image::ExtendedColorType::Rgb8)
                .map_err(|err| err.to_string())?;
        }
        pages.push((jpeg, width, height));
    }

    if pages.is_empty() {
        return Err("No valid images could be downloaded".to_string());
    }

    let page_count = pages.len();
    let total_objects = 2 + page_count * 3;
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = vec![0usize; total_objects + 1];

    begin_object(&mut out, &mut offsets, 1);
    out.extend_from_slice(b"<< /Type /Catalog /Pages 2 0 R >>\n");
    end_object(&mut out);

    begin_object(&mut out, &mut offsets, 2);
    let kids: Vec<String> = (0..page_count)
        .map(|index| format!("{} 0 R", 3 + index * 3))
        .collect();
    out.extend_from_slice(
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>\n",
            kids.join(" "),
            page_count
        )
        .as_bytes(),
    );
    end_object(&mut out);

    for (index, (jpeg, width, height)) in pages.iter().enumerate() {
        let page_id = 3 + index * 3;
        let content_id = page_id + 1;
        let image_id = page_id + 2;
        let page_width = 595.0f64;
        let page_height = (page_width * *height as f64 / *width as f64).clamp(100.0, 12000.0);

        begin_object(&mut out, &mut offsets, page_id);
        out.extend_from_slice(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_width:.2} {page_height:.2}] /Resources << /XObject << /Im0 {image_id} 0 R >> >> /Contents {content_id} 0 R >>\n"
            )
            .as_bytes(),
        );
        end_object(&mut out);

        let content = format!("q\n{page_width:.2} 0 0 {page_height:.2} 0 0 cm\n/Im0 Do\nQ\n");
        begin_object(&mut out, &mut offsets, content_id);
        out.extend_from_slice(format!("<< /Length {} >>\nstream\n", content.len()).as_bytes());
        out.extend_from_slice(content.as_bytes());
        out.extend_from_slice(b"endstream\n");
        end_object(&mut out);

        begin_object(&mut out, &mut offsets, image_id);
        out.extend_from_slice(
            format!(
                "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                jpeg.len()
            )
            .as_bytes(),
        );
        out.extend_from_slice(jpeg);
        out.extend_from_slice(b"\nendstream\n");
        end_object(&mut out);
    }

    let xref_position = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", total_objects + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for id in 1..=total_objects {
        out.extend_from_slice(format!("{:010} 00000 n \n", offsets[id]).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_position}\n%%EOF\n",
            total_objects + 1
        )
        .as_bytes(),
    );
    Ok(out)
}
