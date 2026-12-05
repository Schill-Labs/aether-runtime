local spawner = {}

function spawner.on_start()
    aether.set_timer(2, true, "spawn_tick")
end

function spawner.on_event(name: string, _timer)
    if name == "spawn_tick" then
        local transform = aether.get_transform(aether.self())
        aether.spawn_prefab("marker", transform)
    end
end

return spawner
