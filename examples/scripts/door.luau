local actions = require("shared/actions")
local door = { state = { wasHeld = false, open = false } }

function door.on_tick(_dt: number)
    local pressed = actions.active(aether.input_action("interact"))
    if pressed and not door.state.wasHeld then
        local entity = aether.self()
        local transform = aether.get_transform(entity)
        local offset = if door.state.open then -2 else 2
        transform.translation += vector.create(0, offset, 0)
        aether.set_transform(entity, transform)
        door.state.open = not door.state.open
    end
    door.state.wasHeld = pressed
end

return door
