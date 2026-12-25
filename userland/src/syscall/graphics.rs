use super::{
    FileError, decode_result,
    transport::{invoke_descriptor_syscall, invoke_single_argument_syscall},
};
use core::arch::asm;
use os_abi::{
    GraphicsDocument, GraphicsDocumentNode, GraphicsIndexedUpload, GraphicsInfo, GraphicsText,
    syscall as abi_syscall,
};

pub struct Surface {
    descriptor: usize,
    width: u32,
    height: u32,
}

impl Surface {
    pub fn create(width: u32, height: u32) -> Result<Self, FileError> {
        let result = invoke_descriptor_syscall(
            abi_syscall::GRAPHICS_CREATE_SURFACE,
            u64::from(width),
            u64::from(height),
            0,
        );
        let descriptor = decode_result(result)?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self {
            descriptor,
            width,
            height,
        })
    }

    pub fn upload(&mut self, pixels: &[u32]) -> Result<usize, FileError> {
        let expected = (self.width as usize).checked_mul(self.height as usize);
        if expected != Some(pixels.len()) {
            return Err(FileError::InvalidArgument);
        }
        let length = core::mem::size_of_val(pixels);
        let result: u64;
        unsafe {
            asm!(
                "int 0x80",
                inlateout("rax") abi_syscall::GRAPHICS_UPLOAD_SURFACE => result,
                in("rdi") self.descriptor as u64,
                in("rsi") pixels.as_ptr() as u64,
                in("rdx") length as u64,
                options(nostack)
            );
        }
        decode_result(result as i64)
    }

    pub fn upload_indexed(&mut self, pixels: &[u8], palette: &[u32]) -> Result<usize, FileError> {
        let expected = (self.width as usize).checked_mul(self.height as usize);
        if expected != Some(pixels.len()) || palette.len() != 256 {
            return Err(FileError::InvalidArgument);
        }
        let upload = GraphicsIndexedUpload {
            pixels_ptr: pixels.as_ptr() as u64,
            pixels_len: pixels.len() as u64,
            palette_ptr: palette.as_ptr() as u64,
            palette_entries: palette.len() as u32,
        };
        let result = invoke_descriptor_syscall(
            abi_syscall::GRAPHICS_UPLOAD_INDEXED,
            self.descriptor as u64,
            &upload as *const GraphicsIndexedUpload as u64,
            0,
        );
        decode_result(result)
    }

    pub fn present(&mut self, x: u32, y: u32) -> Result<(), FileError> {
        let result = invoke_descriptor_syscall(
            abi_syscall::GRAPHICS_PRESENT_SURFACE,
            self.descriptor as u64,
            u64::from(x),
            u64::from(y) as usize,
        );
        match decode_result(result)? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    pub fn fill_rect(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        color: u32,
    ) -> Result<(), FileError> {
        let origin = u64::from(x) | (u64::from(y) << 32);
        let size = u64::from(width) | (u64::from(height) << 32);
        let result: u64;
        unsafe {
            asm!(
                "int 0x80",
                inlateout("rax") abi_syscall::GRAPHICS_FILL_RECT => result,
                in("rdi") self.descriptor as u64,
                in("rsi") origin,
                in("rdx") size,
                in("rcx") u64::from(color),
                options(nostack)
            );
        }
        match decode_result(result as i64)? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    pub fn draw_text(
        &mut self,
        x: u32,
        y: u32,
        color: u32,
        scale: u32,
        text: &[u8],
    ) -> Result<usize, FileError> {
        if text.len() > 256 {
            return Err(FileError::TooLarge);
        }
        let draw = GraphicsText {
            x,
            y,
            color,
            text_ptr: text.as_ptr() as u64,
            text_len: text.len() as u32,
            scale,
        };
        let result: u64;
        unsafe {
            asm!(
                "int 0x80",
                inlateout("rax") abi_syscall::GRAPHICS_DRAW_TEXT => result,
                in("rdi") self.descriptor as u64,
                in("rsi") &draw as *const GraphicsText as u64,
                options(nostack)
            );
        }
        decode_result(result as i64)
    }

    pub fn render_document(
        &mut self,
        title: &[u8],
        nodes: &[GraphicsDocumentNode],
    ) -> Result<(), FileError> {
        if title.len() > 256 || nodes.len() > 32 {
            return Err(FileError::TooLarge);
        }
        let mut title_ptr = 0u64;
        if !title.is_empty() {
            title_ptr = title.as_ptr() as u64;
        }
        let mut nodes_ptr = 0u64;
        if !nodes.is_empty() {
            nodes_ptr = nodes.as_ptr() as u64;
        }
        let document = GraphicsDocument {
            title_ptr,
            title_len: title.len() as u32,
            nodes_ptr,
            node_count: nodes.len() as u32,
        };
        let result: u64;
        unsafe {
            asm!(
                "int 0x80",
                inlateout("rax") abi_syscall::GRAPHICS_DOCUMENT_RENDER => result,
                in("rdi") self.descriptor as u64,
                in("rsi") &document as *const GraphicsDocument as u64,
                options(nostack)
            );
        }
        match decode_result(result as i64)? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    pub fn document_hit_test(&mut self, x: u32, y: u32) -> Result<u32, FileError> {
        let result = invoke_descriptor_syscall(
            abi_syscall::GRAPHICS_DOCUMENT_HIT_TEST,
            self.descriptor as u64,
            u64::from(x),
            u64::from(y) as usize,
        );
        let action = decode_result(result)?;
        u32::try_from(action).map_err(|_| FileError::TooLarge)
    }

    pub fn close(self) -> Result<(), FileError> {
        let result = invoke_single_argument_syscall(
            abi_syscall::GRAPHICS_CLOSE_SURFACE,
            self.descriptor as u64,
        );
        match decode_result(result)? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }
}

pub fn graphics_info() -> Result<GraphicsInfo, FileError> {
    let mut info = GraphicsInfo::default();
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::GRAPHICS_INFO => result,
            in("rdi") &mut info as *mut GraphicsInfo as u64,
            options(nostack)
        );
    }
    decode_result(result as i64)?;
    Ok(info)
}
