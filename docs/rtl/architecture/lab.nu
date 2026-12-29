#!/usr/bin/env -S nu --no-config-file

def main [name: string] {
    let reports = 'exp/reports'
    let waves = $reports | path join waves
    if not ($waves | path exists) {
        let lab = $env.CAPD_LAB? | default ($nu.home-path | path join project capd-lab)
        ^ln -sfn ($lab | path join fpga sim_out) $waves
    }
    let dir = $reports | path join $name
    ^typst compile --root $reports ($dir | path join $'($name).typ')
    ^xdg-open ($dir | path join $'($name).pdf')
}
