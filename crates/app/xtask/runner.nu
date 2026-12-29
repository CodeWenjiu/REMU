#!/usr/bin/env -S nu --no-config-file

# An untyped rest parameter preserves external arguments such as --flag='a b' and true.
def --wrapped main [elf_path: string, ...args] {
    if ($elf_path | is-empty) {
        error make {msg: 'expected a non-empty ELF path'}
    }
    let elf = ($elf_path | path expand)
    let manifest = $env.FILE_PWD | path join Cargo.toml
    cd (^cargo locate-project --workspace --manifest-path $manifest --message-format plain | str trim | path dirname)

    # Keep host artifacts out of the embedded target directory removed by clean-app.
    hide-env --ignore-errors CARGO_TARGET_DIR
    let extra = if ($args | is-empty) { [] } else { ['--' ...$args] }
    let program = (
        ^cargo run -p xtask -- print run-remu $elf ...$extra
        | str trim
    )
    if ($program | is-empty) {
        error make {msg: 'xtask print run-remu returned an empty program'}
    }
    exec nu --no-config-file --commands $program
}
