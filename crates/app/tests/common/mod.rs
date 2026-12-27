//! Shared by the tests that need a file.

/// A page with these rows. `form` is drawn if the page asks for `/X Do`.
pub fn pdf(content: &str, form: &str) -> Vec<u8> {
    let stream =
        |head: &str, s: &str| format!("<< {head} /Length {} >>\nstream\n{s}\nendstream", s.len());
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources \
         << /Font << /F1 5 0 R >> /XObject << /X 6 0 R >> >> >>"
            .to_string(),
        stream("", content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /X 6 0 R >> >>",
            form,
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut table = String::from("xref\n0 7\n0000000000 65535 f \n");
    for (n, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let start = out.len();
    out += &format!("{table}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF");
    out.into_bytes()
}
