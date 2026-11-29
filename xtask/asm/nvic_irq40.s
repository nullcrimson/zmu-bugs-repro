movw r0, #0xe104
movt r0, #0xe000
mov.w r1, #0x100
str r1, [r0]
str.w r1, [r0, #0x100]
cpsie i
nop
nop
b .
