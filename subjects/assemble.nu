#!/usr/bin/env -S nu --no-config-file

const here = path self .

def main [name: string, shared: path, out: path] {
    let dir = $here | path join $name
    let local = open --raw ($dir | path join filelist.f) | lines
        | where { |line| $line != '' and not ($line starts-with '#') }
        | each { |line| $dir | path join $line }
    let boundary = [IbusDpiDevice BusDpiDevice BenchTimer Clint] | each { |module| $shared | path join $'($module).sv' }
    let rust_dpi = [NzeaDpiIbusRead NzeaDpiBusRead NzeaDpiBusWrite]
        | each { |module| $shared | path join $'($module).sv' }
        | where { |file| $file | path exists }
    let sources = $local ++ $boundary ++ $rust_dpi
    let stats = glob ($dir | path join '*.stats.toml')
    let boxes = glob ($shared | path join 'stat_*.sv')
    if ($stats | is-empty) or ($boxes | is-empty) { error make {msg: 'Missing stats metadata or RTL'} }
    let files = $sources ++ $boxes ++ $stats
    let names = $files | path basename | append filelist.f
    for file in $files {
        if not ($file | path exists) { error make {msg: $'Missing file ($file)'} }
    }
    let duplicates = $names | uniq --repeated
    if ($duplicates | is-not-empty) { error make {msg: $'Duplicate file names ($duplicates | str join ", ")'} }
    if ($out | path exists) { rm --recursive $out }
    mkdir $out
    cp ...$files $out
    $sources | path basename | where { |file| $file ends-with '.sv' } | to text | save ($out | path join filelist.f)
    print $'Assembled subjects/($name) into ($out | path expand)'
}
