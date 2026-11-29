movs r0, #0
cmp r0, #0
mvn r1, #1
it eq
moveq r2, #1
b .
