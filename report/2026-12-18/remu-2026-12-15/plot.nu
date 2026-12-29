const ink = '#172941'
const muted = '#50647a'
const blue = '#1958ac'
const orange = '#c24c16'
const teal = '#00856b'
const ticks = [2 3 4 5 6 7 7.6]

def label [x, y, text, size = 17, color = '#50647a', anchor = 'start'] {
    $'<text x="($x)" y="($y)" font-size="($size)" fill="($color)" text-anchor="($anchor)">($text)</text>'
}

def line [x, y, x2, y2, color = '#dae3ed', width = 1] {
    $'<path d="M($x) ($y) L($x2) ($y2)" stroke="($color)" stroke-width="($width)"/>'
}

def dot [x, y, color] {
    $'<circle cx="($x)" cy="($y)" r="3.8" fill="white" stroke="($color)" stroke-width="2"/>'
}

def curve [xs, ys, color, dash = 'none'] {
    let points = $xs | zip $ys | each { |p| $'($p.0 | into string -d 2),($p.1 | into string -d 2)' } | str join ' '
    $'<polyline points="($points)" fill="none" stroke="($color)" stroke-width="2.8" stroke-dasharray="($dash)" stroke-linejoin="round"/>'
}

def svg [path, width, height] {
    let body = $in
    [
        $'<svg xmlns="http://www.w3.org/2000/svg" width="($width)" height="($height)" viewBox="0 0 ($width) ($height)">'
        '<rect width="100%" height="100%" fill="white"/>'
        '<g font-family="Source Han Sans SC, Noto Sans CJK SC, sans-serif">'
        ...$body
        '</g></svg>'
    ] | str join (char nl) | save --force $path
}

export def comparison [path, times, results, summary] {
    let step = [1 (($results | get peak | math max) / 5 | math ceil)] | math max
    let tx = { |t| 80 + ($t - 2) / 5.6 * 990 }
    let xs = $times | each $tx
    let gridlines = 0..5 | each { |i|
        let y = 510 - 64 * $i
        [(line 80 $y 1070 $y) (label 65 ($y + 6) ($i * $step) 16 $muted end)]
    } | flatten
    let axis = $ticks | each { |t|
        let x = do $tx $t
        [(line $x 190 $x 510) (label $x 538 $t 16 $muted middle)]
    } | flatten
    let plots = $results | zip [[50 $blue none] [560 $orange '8 5']] | each { |pair|
        let r = $pair.0
        let style = $pair.1
        let title = $'($r.name)   RMS ($r.rms | into string -d 3) mm   峰值 ($r.peak | into string -d 3) mm'
        let ys = $r.values | each { |v| 510 - 64 * $v / $step }
        [
            (curve [$style.0 ($style.0 + 40)] [117 117] $style.1 $style.2)
            (label ($style.0 + 54) 123 $title 18 $style.1)
            (curve $xs $ys $style.1 $style.2)
        ]
    } | flatten
    [
        (label 48 46 'Panda 末端跟踪误差：指令延迟对比' 29 $ink)
        (label 48 81 'Host + MuJoCo   /   位置伺服开环指令回放   /   350 个运动样本   /   步进前同刻比较，不平移曲线')
        (label 48 164 '三维误差（mm）' 17 $ink)
        (label 1070 164 $summary 17 $muted end)
        ...$gridlines ...$axis ...$plots
        (label 575 578 '仿真采样时间（s）' 18 $ink middle)
    ] | svg $path 1120 600
}

export def tracking [path, rows, errors] {
    let tx = { |t| 140 + (($t | into float) - 2) / 5.6 * 1010 }
    let xs = $rows | get t_sample_s | each $tx
    mut body = [
        (label 50 48 'Panda 末端轨迹与跟踪误差' 30 $ink)
        (label 50 83 'Host + MuJoCo   /   世界坐标系   /   350 个运动样本   /   提交前采样')
        (line 55 120 90 120 $blue 3) (label 103 126 '参考位置' 18 $ink)
        (dot 255 120 $teal) (label 271 126 'IK 指令位置（每 10 个样本标一点）' 18 $ink)
        (line 635 120 670 120 $orange 3) (label 685 126 '仿真实测位置' 18 $ink)
        (label 1150 126 '位置与误差单位：mm' 17 $muted end)
    ]
    for panel in ([[X 400 50] [Y -160 80] [Z 520 40] [误差 0 6]] | enumerate) {
        let name = $panel.item.0
        let bottom = 305 + $panel.index * 196
        let ty = { |v| $bottom - 36 * ($v - $panel.item.1) / $panel.item.2 }
        $body ++= [(label 41 ($bottom - 64) $name 20 $ink middle)]
        for i in 0..4 {
            let v = $panel.item.1 + $i * $panel.item.2
            let y = do $ty $v
            $body ++= [(line 140 $y 1150 $y) (label 122 ($y + 6) $v 16 $muted end)]
        }
        for t in $ticks {
            let x = do $tx $t
            $body ++= [(line $x ($bottom - 144) $x $bottom)]
            if $panel.index == 3 { $body ++= [(label $x ($bottom + 30) $t 17 $muted middle)] }
        }
        if $panel.index < 3 {
            for pair in [[ref $blue] [meas_before $orange] [cmd $teal]] {
                let key = $'($name | str lowercase)_($pair.0)_m'
                let ys = $rows | get $key | each { |v| do $ty (1000 * ($v | into float)) }
                if $pair.0 == 'cmd' {
                    $body ++= ($xs | zip $ys | every 10 | each { |p| dot $p.0 $p.1 $teal })
                } else { $body ++= [(curve $xs $ys $pair.1)] }
            }
        } else {
            let title = $'跟踪误差   RMS ($errors.rms | into string -d 3) mm    /    峰值 ($errors.peak | into string -d 3) mm'
            let ys = $errors.values | each $ty
            $body ++= [
                (label 140 ($bottom - 162) $title 18 $ink) (curve $xs $ys $orange)
                (dot ($xs | get $errors.index) ($ys | get $errors.index) $orange)
            ]
        }
    }
    $body | append (label 645 962 '仿真采样时间（s）' 18 $ink middle) | svg $path 1200 980
}
