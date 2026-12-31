fn native_process_arguments(
    arguments: impl IntoIterator<Item = std::ffi::OsString>,
) -> NativeOutcome {
    let arguments = arguments
        .into_iter()
        .enumerate()
        .map(|(index, argument)| {
            argument.into_string().map(V::string).map_err(|_| {
                NativeExit::failure(V::adt(
                    "std/process::InvalidArgumentEncoding",
                    V::Int(index as i64),
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(V::Array(Shared::new(arguments)))
}

fn native_process_environment(name: &V) -> NativeOutcome {
    let text = native_text(name);
    if text.is_empty() || text.contains('\0') {
        return Err(NativeExit::failure(V::adt(
            "std/process::InvalidEnvironmentName",
            name.clone(),
        )));
    }
    let value = std::env::var_os(text)
        .map(|value| native_process_environment_value(name, value))
        .transpose()?;
    Ok(native_maybe(value))
}

fn native_process_environment_value(name: &V, value: std::ffi::OsString) -> NativeOutcome {
    value.into_string().map(V::string).map_err(|_| {
        NativeExit::failure(V::adt(
            "std/process::InvalidEnvironmentEncoding",
            name.clone(),
        ))
    })
}

fn native_process_directory(directory: std::io::Result<std::path::PathBuf>) -> NativeOutcome {
    if let Some(text) = directory
        .ok()
        .and_then(|directory| native_portable_host_path(&directory))
    {
        return Ok(native_path_string(text));
    }
    Err(NativeExit::failure(V::adt(
        "std/process::CurrentDirectoryUnavailable",
        V::Unit,
    )))
}

pub fn native_process_operation(name: &str, argument: V) -> V {
    match name {
        "std/process::signals" => native_process_signals(argument),
        "std/process::arguments" => {
            assert!(matches!(argument, V::Unit));
            V::leaf(vec![], |_, _| {
                native_process_arguments(std::env::args_os().skip(1))
            })
        }
        "std/process::environment" => V::leaf(vec![argument], |captures, _| {
            native_process_environment(&captures[0])
        }),
        "std/process::currentDirectory" => {
            assert!(matches!(argument, V::Unit));
            V::leaf(vec![], |_, _| {
                native_process_directory(std::env::current_dir())
            })
        }
        _ => panic!("Rust ABI: unsupported Process operation"),
    }
}

#[cfg(test)]
mod process_tests {
    use super::*;

    #[test]
    fn arguments_keep_order_empty_values_and_unicode() {
        let values = native_process_arguments(["", "--flag", "雪🙂", "a\nb"].map(Into::into))
            .unwrap_or_else(|_| panic!());
        let V::Array(values) = values else { panic!() };
        assert_eq!(
            values.get().iter().map(native_text).collect::<Vec<_>>(),
            ["", "--flag", "雪🙂", "a\nb"]
        );
        drop(values);
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn invalid_environment_names_fail_only_when_the_plan_runs() {
        for name in ["", "a\0b", "\0", "雪🙂\0"] {
            let plan = native_process_operation("std/process::environment", V::text(name));
            for _ in 0..2 {
                let Err(NativeExit::Failure(error)) = NativeContext::default().root(plan.clone())
                else {
                    panic!("expected InvalidEnvironmentName")
                };
                assert!(error.value.tagged("std/process::InvalidEnvironmentName"));
                assert_eq!(native_text(&error.value.payload()), name);
            }
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn directories_use_portable_separators_and_typed_failures() {
        #[cfg(windows)]
        let portable = [
            ("C:\\a\\b", "C:/a/b"),
            ("\\\\server\\share\\a", "//server/share/a"),
        ];
        #[cfg(not(windows))]
        let portable = [("/雪🙂/a", "/雪🙂/a"), ("/", "/")];
        for (input, expected) in portable {
            let path = native_process_directory(Ok(input.into())).unwrap_or_else(|_| panic!());
            assert_eq!(native_path_text(&path), expected);
        }
        for directory in [
            Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
            Ok("".into()),
            Ok("/a\0b".into()),
            #[cfg(not(windows))]
            Ok("/a\\b".into()),
        ] {
            let Err(NativeExit::Failure(error)) = native_process_directory(directory) else {
                panic!("expected CurrentDirectoryUnavailable")
            };
            assert!(error
                .value
                .tagged("std/process::CurrentDirectoryUnavailable"));
            assert!(matches!(error.value.payload(), V::Unit));
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[cfg(unix)]
    #[test]
    fn host_bytes_that_are_not_utf8_are_typed_failures() {
        use std::os::unix::ffi::OsStringExt;
        let bytes = || std::ffi::OsString::from_vec(b"bad\xff\xed\xa0\x80".to_vec());
        let failure = |outcome: NativeOutcome| {
            let Err(NativeExit::Failure(error)) = outcome else {
                panic!("expected a typed failure")
            };
            error.value.clone()
        };
        let argument = failure(native_process_arguments(["ok".into(), bytes()]));
        assert!(argument.tagged("std/process::InvalidArgumentEncoding"));
        assert!(matches!(argument.payload(), V::Int(1)));
        let value = failure(native_process_environment_value(&V::text("NAME"), bytes()));
        assert!(value.tagged("std/process::InvalidEnvironmentEncoding"));
        assert_eq!(native_text(&value.payload()), "NAME");
        let directory = failure(native_process_directory(Ok(bytes().into())));
        assert!(directory.tagged("std/process::CurrentDirectoryUnavailable"));
        drop((argument, value, directory));
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
