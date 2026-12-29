use std/assert

def main [] {
    let report = 'target/ibex-boot.json'
    let result = do {
        ^just run-app hello_world target=riscv32i backend=cosim sim-opt=target=ibex --batch -- --run-report $report
    } | complete
    let log = $result.stdout + $result.stderr
    assert equal $result.exit_code 0 $log
    assert ($log | str contains 'Answer: 42')
    assert not ($log | str contains 'Illegal instruction')
    let node = open $report | get nodes.0
    assert $node.complete
    assert equal $node.reason success
    $node | select reason cycles
}
