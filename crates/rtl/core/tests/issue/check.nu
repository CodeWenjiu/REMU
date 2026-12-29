#!/usr/bin/env nu

def main [rtl: path] {
    let dir = $rtl | path expand
    const root = path self ../../../../..
    cd $root
    with-env { NZEA_ISSUE_RTL: $dir } {
        ^cargo test --locked --quiet -j 2 -p rtl_core --test issue
    }
}
