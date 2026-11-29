movw r0, #0xe104
movt r0, #0xe000
movs r1, #1
str r1, [r0]
ldr r2, [r0, #-4]
ldr r3, [r0]
b .
