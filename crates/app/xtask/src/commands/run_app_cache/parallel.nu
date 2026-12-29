def run-builds [jobs: list<closure>] {
    # Wait for every job before exiting so no build can outlive a failed sibling.
    let failures = ($jobs | par-each {|job|
        $env.CARGO_TERM_QUIET = ($env.CARGO_TERM_QUIET? | default -e 'true')
        try {
            do $job
            0
        } catch {|err|
            if ($err.exit_code? == null) { print --stderr $err.msg }
            $err.exit_code? | default 1
        }
    } | where {|status| $status != 0 } | collect)
    if ($failures | is-not-empty) { exit ($failures | first) }
}
