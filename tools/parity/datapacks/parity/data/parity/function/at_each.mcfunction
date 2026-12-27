execute as @e[type=pig] at @s run function parity:mark
execute as @e[type=pig] at @s if function parity:returns_five run tp @s ~ ~2 ~
