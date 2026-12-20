use crate::error::{message, Result};

#[cfg(target_os = "macos")]
pub(super) struct OcrPdf(objc2::rc::Retained<objc2_pdf_kit::PDFDocument>);

#[cfg(target_os = "macos")]
impl OcrPdf {
    pub fn open(bytes: &[u8]) -> Result<Self> {
        use objc2::{rc::autoreleasepool, AnyThread};
        use objc2_foundation::NSData;
        use objc2_pdf_kit::PDFDocument;

        autoreleasepool(|_| {
            let data = NSData::with_bytes(bytes);
            // PDFKit retains the document data while the document is live.
            let pdf = unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &data) }
                .ok_or_else(|| message("macOS could not render this PDF."))?;
            if unsafe { pdf.isLocked() } {
                return Err(message("This PDF is password protected."));
            }
            Ok(Self(pdf))
        })
    }

    pub fn pages(&self) -> usize {
        unsafe { self.0.pageCount() }
    }

    pub fn recognize(&self, page_number: usize) -> Result<String> {
        use objc2::{rc::autoreleasepool, AnyThread};
        use objc2_foundation::{NSArray, NSDictionary, NSSize};
        use objc2_pdf_kit::PDFDisplayBox;
        use objc2_vision::{
            VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
        };

        // The page and each framework object stay on this worker thread. No
        // intermediate image or recognized text is written to the filesystem.
        autoreleasepool(|_| {
            let index = page_number
                .checked_sub(1)
                .ok_or_else(|| message("Invalid PDF page."))?;
            let page = unsafe { self.0.pageAtIndex(index) }
                .ok_or_else(|| message("This PDF page is unavailable."))?;
            let bounds = unsafe { page.boundsForBox(PDFDisplayBox::CropBox) };
            let (mut width, mut height) = (bounds.size.width, bounds.size.height);
            if unsafe { page.rotation() } % 180 != 0 {
                std::mem::swap(&mut width, &mut height);
            }
            if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
                return Err(message("This PDF page has invalid dimensions."));
            }
            let scale = 2480.0 / width.max(height);
            let size = NSSize::new((width * scale).max(1.0), (height * scale).max(1.0));
            let image = unsafe { page.thumbnailOfSize_forBox(size, PDFDisplayBox::CropBox) };
            let data = image
                .TIFFRepresentation()
                .ok_or_else(|| message("Could not render this PDF page for OCR."))?;
            let handler = VNImageRequestHandler::initWithData_options(
                VNImageRequestHandler::alloc(),
                &data,
                &NSDictionary::dictionary(),
            );
            let request = VNRecognizeTextRequest::new();
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
            request.setUsesLanguageCorrection(true);
            let requests = NSArray::<VNRequest>::from_slice(&[&request]);
            handler.performRequests_error(&requests).map_err(|error| {
                message(format!(
                    "macOS could not recognize text on this PDF page ({} {}).",
                    error.domain(),
                    error.code()
                ))
            })?;
            let mut text = String::new();
            if let Some(results) = request.results() {
                for result in results.iter() {
                    if let Some(candidate) = result.topCandidates(1).iter().next() {
                        text.push_str(&candidate.string().to_string());
                        text.push('\n');
                        if text.len() >= 256 * 1024 {
                            return Err(message("OCR output exceeded the page size limit."));
                        }
                    }
                }
            }
            Ok(text)
        })
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) struct OcrPdf;
#[cfg(not(target_os = "macos"))]
impl OcrPdf {
    pub fn open(_: &[u8]) -> Result<Self> {
        Err(message("PDF OCR requires macOS."))
    }
    pub fn pages(&self) -> usize {
        0
    }
    pub fn recognize(&self, _: usize) -> Result<String> {
        Err(message("PDF OCR requires macOS."))
    }
}
