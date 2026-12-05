local actions = require("shared/actions")
local pickup = {}

function pickup.on_start()
    aether.listen("collect")
end

function pickup.on_event(name: string, amount)
    if name == "collect" and type(amount) == "number" and amount > 0 then
        actions.addCount("collected", amount)
        aether.despawn(aether.self())
    end
end

return pickup
