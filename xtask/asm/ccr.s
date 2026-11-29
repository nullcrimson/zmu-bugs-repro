movw r0, #0xed14
movt r0, #0xe000
movs r1, #0x10
str r1, [r0]
ldr r2, [r0]
b .
