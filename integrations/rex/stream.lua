-- Rex delivers process output in arbitrary chunks. Each private pipe has
-- one writer. Only the receiver waits for replies, one request at a time.
local function lines(accept)
  local tail = ""
  return function(chunk)
    local data, first = tail .. chunk, 1
    while true do
      local last = data:find("\n", first, true)
      if not last then break end
      if last > first then accept(assert(rex.json.decode(data:sub(first, last - 1)))) end
      first = last + 1
    end
    tail = data:sub(first)
    assert(#tail <= 256 * 1024, "oversized plugin message")
  end
end

local function disconnected()
  rex.stop() -- Stop the event loop and abort any in-flight operation.
  error("input manager disconnected", 0)
end

local function send(message)
  if not io.stdout:write(assert(rex.json.encode(message)), "\n") or not io.stdout:flush() then
    disconnected()
  end
end

local function request(message)
  send(message)
  local line = io.stdin:read("*l")
  if not line then disconnected() end
  local reply = assert(rex.json.decode(line))
  if reply.error then error(reply.error, 0) end
  return reply
end

return {lines = lines, send = send, request = request, heartbeat = 5}
