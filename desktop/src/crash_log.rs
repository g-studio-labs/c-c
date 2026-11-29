//! Un cierre sin panic también queda en el diario (command-and-control-589).
//!
//! El gancho de panics de `file_log` sólo ve lo que revienta en Rust. Un
//! fallo nativo (un acceso inválido en el driver de la gráfica o en
//! libwebrtc, un `abort()` de C++) cierra el proceso sin pasar por él: en
//! Windows 10 la ventana desaparecía al minimizar la sala y el diario no decía
//! nada. Aquí se apunta qué excepción fue y en qué módulo antes de que el
//! sistema cierre la app; no se intenta seguir.

/// La línea que se escribe: el código, qué es, la dirección y el módulo.
pub(crate) fn crash_line(code: u32, address: usize, module: Option<&str>) -> String {
    let what = match code {
        0xC000_0005 => "acceso a memoria inválido",
        0xC000_001D => "instrucción ilegal",
        0xC000_0094 => "división entera por cero",
        0xC000_00FD => "desbordamiento de pila",
        0xC000_0374 => "montículo corrupto",
        0xC000_0409 => "comprobación de seguridad (buffer desbordado)",
        0xE06D_7363 => "excepción de C++ sin capturar",
        0x8000_0003 => "punto de parada",
        _ => "excepción nativa",
    };
    let module = module.map(|path| path.rsplit(['\\', '/']).next().unwrap_or(path)).unwrap_or("módulo desconocido");
    format!("crash nativo: {what} (0x{code:08X}) en 0x{address:X} ({module}); la app se cierra")
}

/// La línea de un `abort()` (SIGABRT): lo que llama libwebrtc o abseil al
/// fallar un `CHECK`.
pub(crate) fn abort_line() -> String {
    "crash nativo: abort() (SIGABRT), probablemente un CHECK de C++; la app se cierra".to_string()
}

#[cfg(windows)]
pub fn install() {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT};

    unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
        let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
        if let Some(record) = record {
            let address = record.ExceptionAddress as usize;
            let mut module: HMODULE = std::ptr::null_mut();
            let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
            let name = if unsafe { GetModuleHandleExW(flags, record.ExceptionAddress as *const u16, &mut module) } != 0 {
                let mut buffer = [0u16; 260];
                let length = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
                (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]))
            } else {
                None
            };
            log::error!("{}", crash_line(record.ExceptionCode as u32, address, name.as_deref()));
            log::logger().flush();
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    // El `abort()` del CRT de Windows levanta SIGABRT antes de salir.
    const SIGABRT: i32 = 22;
    unsafe extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    extern "C" fn on_abort(_: i32) {
        log::error!("{}", abort_line());
        log::logger().flush();
    }

    unsafe {
        SetUnhandledExceptionFilter(Some(on_crash));
        signal(SIGABRT, on_abort as usize);
    }
}

#[cfg(not(windows))]
pub fn install() {}

#[cfg(test)]
mod tests {
    use super::{abort_line, crash_line};

    /// Lo que se lee de lejos dice qué fue, dónde y en qué módulo, sin la
    /// ruta entera (lleva el nombre de la persona en `C:\Users\…`).
    ///
    /// Roturas que atrapa: un código sin nombre, una línea sin el módulo o
    /// con la ruta de la carpeta del usuario, una dirección perdida.
    #[test]
    fn a_native_crash_says_what_where_and_in_which_module() {
        let line = crash_line(0xC000_0005, 0x7ffa_1234, Some(r"C:\Users\someone\AppData\Local\cac\cac-desktop.exe"));
        assert_eq!(line, "crash nativo: acceso a memoria inválido (0xC0000005) en 0x7FFA1234 (cac-desktop.exe); la app se cierra");
        assert!(crash_line(0xC000_0409, 1, Some(r"C:\Windows\System32\nvwgf2umx.dll")).contains("buffer desbordado") && crash_line(0xC000_0409, 1, Some(r"C:\Windows\System32\nvwgf2umx.dll")).contains("(nvwgf2umx.dll)"));
        assert!(crash_line(0x1234_5678, 1, None).contains("excepción nativa (0x12345678)") && crash_line(0x1234_5678, 1, None).contains("módulo desconocido"));
        assert!(abort_line().contains("SIGABRT"));
    }
}
