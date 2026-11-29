movw r0, #0xed88
movt r0, #0xe000
mov.w r1, #0xf00000
str r1, [r0]
dsb
isb
vmov.f32 s0, #1.0
vmov.f32 s1, #2.0
movs r2, #0
cmp r2, #0
it mi
vmovmi.f32 s0, s1
vmov r3, s0
b .
