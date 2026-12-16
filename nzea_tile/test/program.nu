use ../../nzea_core/test/asm/build-elf.nu

export def main [name: string, target: string, out: path] {
    build-elf $name $target $out
    cd $out
    let elf = $'($name)-($target).elf'
    ^sha256sum $elf | ^tee $'($name).sha256' | print
    ^llvm-objcopy -O binary --only-section=.text $elf $'($name).bin'
    $elf
}

export def hex [name: string, width: int] {
    let dest = $'($name).hex'
    ^od -An -v $'-w($width)' $'-tx($width)' $'($name).bin' out> $dest
    open --raw $dest | lines | length
}

export def run-test [name: string, log: path, seconds: int, pattern: string, ...args: string] {
    ^timeout $'($seconds)s' vvp $'($name).vvp' ...$args | ^tee $log
    if not (open --raw $log | lines | any { |line| $line =~ $pattern }) {
        error make {msg: $'Missing pass marker in ($log)'}
    }
}
