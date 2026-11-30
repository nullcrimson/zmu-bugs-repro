movs r1, #0
movs r2, #0
movs r0, #0
cmp r0, #0
ite ne
movne r1, #1
moveq r2, #1
b .
