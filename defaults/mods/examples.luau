-- Example mods. Every command registered here shows up in the command bar (Cmd+T).
-- Save this file and the commands update at once. The API is in docs/configuration.md.

lointain.command({ id = "random-article", title = "Random Wikipedia article", keywords = "wiki read surprise" }, function()
  lointain.open("https://en.wikipedia.org/wiki/Special:Random")
end)

lointain.command({ id = "search-tabs-on-hn", title = "Discuss this page on Hacker News", keywords = "hn comments" }, function()
  for _, tab in lointain.tabs() do
    if tab.active then
      lointain.open("https://news.ycombinator.com/from?site=" .. (string.match(tab.url, "://([^/]+)") or ""))
      return
    end
  end
  lointain.notify("No page open")
end)

-- Two more to copy from, switched off so they don't crowd the bar:
--
-- lointain.command({ id = "count-tabs", title = "How many tabs are open here?", keywords = "count stats" }, function()
--   local n = 0
--   for _ in lointain.tabs() do n += 1 end
--   lointain.notify(n .. " tabs in " .. lointain.space())
-- end)
--
-- lointain.command({ id = "look", title = "Open colour and transparency, from a mod", keywords = "appearance colors" }, function()
--   lointain.run("appearance.open")
-- end)
