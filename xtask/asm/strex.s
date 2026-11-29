movw r0, #0
movt r0, #0x2000
movs r1, #7
str r1, [r0]
movs r2, #5
strex r3, r2, [r0]
ldr r4, [r0]
b .
