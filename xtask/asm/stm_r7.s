movw r4, #0
movt r4, #0x2000
movs r0, #0
str r0, [r4]
movs r7, #7
stmia r4!, {r7}
b .
