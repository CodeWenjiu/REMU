def workspace-inputs [] {
    let home = ($env.CARGO_HOME? | default -e $'($env.HOME)/.cargo')
    let extra = [
        $'($home)/config' $'($home)/config.toml'
        ../.cargo/config ../.cargo/config.toml $env.SLINT_DEFAULT_FONT?
    ] | compact | where {|file| ($file | path exists) and ($file | path expand | path type) == file }
    let roots = [
        remu_app crates/remu crates/macro crates/proc_macro .cargo Cargo.toml Cargo.lock rust-toolchain.toml
        flake.nix flake.lock nix configs justfile ...$extra ''
    ] | str join (char nul)

    # Spike checks its vendored sources when loading its shared library.
    let prune = [
        '(' -path crates/remu/simulator/simulators/spike/spike -o -path crates/proc_macro/src/nzea
        -o -name .direnv -o -name .git
        -o -name target -o -name .sccache ')' -prune -o
    ]
    # Collect each external separately: a later pipeline stage can mask a failure.
    let files = ($roots | ^find -L -files0-from - ...$prune -type f -printf '%p:%s:%T@:%C@\0' | into binary)
    let sorted = ($files | LC_ALL=C ^sort -z | into binary)
    let whitelist = '^(PATH|PWD|RUST(C.*|FLAGS|UP_TOOLCHAIN)|CARGO_(BUILD|TARGET|PROFILE|ENCODED|HOME).*|CC|CXX|AR|LD|CFLAGS|CXXFLAGS|LDFLAGS|MUJOCO_DIR|MUJOCO_MENAGERIE_DIR|SLINT_DEFAULT_FONT)$'
    let vars = ($env | transpose name value | where name =~ $whitelist | sort-by name | to nuon --raw | into binary)
    [$sorted $vars] | bytes collect | hash sha256
}

def --wrapped main [...args] {
    hide-env -i CARGO_MANIFEST_DIR REMU_BUILD_INPUTS
    let target = ($env.CARGO_TARGET_DIR? | default -e $env.CARGO_BUILD_TARGET_DIR? | default -e target)
    let xtask = $'($target)/debug/xtask'
    let stamp = $'($xtask).build'
    let key = try { workspace-inputs } catch { '' }
    let fresh = try {
        ^test -x $xtask -a -s $stamp -a '!' $xtask -nt $stamp
        (open --raw $stamp | str trim --right --char "\n") == $key
    } catch { false }
    if ($key | is-empty) or not $fresh {
        ^cargo build -p xtask --target-dir $target
        $"($key)\n" | save --force --raw $stamp
    }

    let script = with-env {
        REMU_BUILD_INPUTS: $key
        CARGO_MANIFEST_DIR: $'($env.PWD)/remu_app/hal/xtask'
    } { ^$xtask print run-app ...$args }
    if ($args | first 1 | any { |arg| $arg in ['--help' '-h' '--version' '-V'] }) {
        print $script
        return
    }
    exec nu --no-config-file --commands $script
}
