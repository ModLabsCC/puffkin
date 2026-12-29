execute as @e[tag=display_scene_moving] at @s run tp @s ~4 ~ ~
execute as @e[tag=display_scene_moving] run data merge entity @s {start_interpolation:0,interpolation_duration:40,transformation:{left_rotation:{axis:[0f,1f,0f],angle:2.3562f},right_rotation:[0f,0f,0f,1f],scale:[0.9f,0.6f,0.3f],translation:[0f,0f,0f]}}
schedule function display_scene:move_back 3s
