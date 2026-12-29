#!/usr/bin/env nu

def main [--output: path] {
    let gem5 = $env.GEM5? | default '/workspace/gem5-lab/build/X86/gem5.opt'
    let lab = $env.LAB? | default '/workspace/gem5-lab/lab2'
    let out = $output | default { $env | transpose key value | where key == OUT | get value | get -o 0 } | default ($lab | path join results)
    let original = '202608013282144'
    let reversed = '441282310806202'
    let cases = [[name cpu freq mem input];
        [base TimingSimpleCPU 1GHz DDR3_1600_8x8 $original]
        [base-rev TimingSimpleCPU 1GHz DDR3_1600_8x8 $reversed]
        [minor MinorCPU 1GHz DDR3_1600_8x8 $reversed]
        [2ghz TimingSimpleCPU 2GHz DDR3_1600_8x8 $reversed]
        [ddr32133 TimingSimpleCPU 1GHz DDR3_2133_8x8 $reversed]
    ]
    for case in $cases {
        let dir = $out | path join $case.name
        mkdir $dir
        (^$gem5 -d $dir ($lab | path join lab21.py) --cpu $case.cpu --freq $case.freq
            --mem $case.mem --binary ($lab | path join factor) --args $case.input)
    }
}
