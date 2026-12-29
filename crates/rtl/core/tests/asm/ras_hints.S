    .section .text
    .globl _start
_start:
    auipc x1, 0
    jalr  x1, 16(x1)
    jalr  x0, 0(x5)
    sw    x0, 264(x0)
    jalr  x5, 0(x1)
    auipc x6, 0
    jalr  x0, 12(x6)
    sw    x0, 264(x0)
    jalr  x1, 20(x6)
    j     done
    jalr  x0, 0(x1)
    sw    x0, 264(x0)
done:
    li    x9, 1
1:  j     1b
