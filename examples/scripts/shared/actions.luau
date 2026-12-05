local actions = {}

function actions.active(input: number): boolean
    return input > 0.5
end

function actions.addCount(name: string, amount: number)
    local count = aether.get_game_var(name)
    if type(count) ~= "number" then
        count = 0
    end
    aether.set_game_var(name, count + amount)
end

return actions
