#!/usr/bin/env -S nu --no-config-file

def main [target: string = ''] {
    let arg = if $target == '' { date now | format date '%F' } else { $target }
    let src = if ($arg | path type) == 'file' { $arg } else { 'report' | path join $arg main.typ }
    if not ($src | path exists) {
        let paths = glob 'report/*/*.typ' | sort | str join (char nl)
        error make {msg: $'No report for ($arg)(char nl)($paths)'}
    }
    let pdf = $src | path parse | update extension pdf | path join
    if not ($pdf | path exists) or (ls $src | first | get modified) > (ls $pdf | first | get modified) {
        ^typst compile $src
    } else {
        print $'Up to date ($pdf)'
    }
    ^setsid --fork pdfpc -s -S $pdf out+err> /dev/null
}
