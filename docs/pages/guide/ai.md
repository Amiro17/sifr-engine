# Work with an AI agent

Sifr is built so that an AI agent can do the whole job: write the scene, see the result, correct it and export the video. A scene is one JSON file, every command can answer in JSON, and the agent can look at any frame.

Sifr contains no AI itself. You bring the agent you like.

## In a coding agent

If your agent can run commands on your computer, tell it something like this:

```text
Install Sifr (https://engine.sifrstudio.app/guide/install/) and read its guide,
https://engine.sifrstudio.app/llms-full.txt. Then make scene.json: show why the
area of a circle is pi r squared. Run sifr check and sifr lint, look at the
picture from sifr storyboard, and fix what you see. Then export the video.
```

If you have [installed Sifr](install.md) already, leave out the first sentence.

`AGENTS.md` is the complete guide to writing scenes, made for agents. This site has it as [one text file](../llms-full.txt).

## The loop it follows

| Step | Command | What the agent learns |
| --- | --- | --- |
| Discover | `sifr types --json` | every object, property and default |
| Write | `scene.json`, or `sifr set` and `sifr apply` | each edit is checked, and can be undone |
| Check | `sifr check scene.json --json` | the place of a mistake, the reason and a hint |
| Lay out | `sifr lint scene.json --json` | what overlaps, is cut off or is too small |
| Look | `sifr storyboard scene.json -o board.png` | the whole animation in one picture |
| Look closer | `sifr render scene.json -f b2@0.5 -o frame.png` | any single moment |
| Export | `sifr export scene.json` | the finished video |

A misspelled property, for example, comes back like this. The hint lists the names that exist, so the agent can correct itself:

```text
{"ok":false,"problem":{"at":"node `ball`","code":"unknown-prop",
 "hint":"`circle` props are: axes, pos, radius, color, fill, width, ...",
 "message":"node `ball`: node type `circle` has no property `radus`"}}
```

Codes stay the same between versions. [All of them](../reference/problems.md) are listed.

## In an app that speaks MCP

Sifr is also a [Model Context Protocol](https://modelcontextprotocol.io/) server. The agent then gets tools for checking, editing and exporting, and sees the pictures it renders.

```sh
sifr mcp --root scenes
```

Your app starts that command itself. In most apps you add it like this, with the full path of your own folder:

```text
{
  "mcpServers": {
    "sifr": { "command": "sifr", "args": ["mcp", "--root", "/path/to/scenes"] }
  }
}
```

These are its tools:

| Tools | For |
| --- | --- |
| `guide`, `types` | learning the format and what can be drawn |
| `new_scene`, `set`, `apply` | writing and changing a scene; each change returns its undo |
| `check`, `lint`, `info`, `eval` | finding mistakes and reading values |
| `render`, `storyboard` | pictures the agent can look at |
| `fit_audio`, `captions` | narration and subtitles |
| `export` | the video |

The server only reads and writes inside that folder. It works on your computer; what your AI app sends to its own provider is up to that app.

## What helps

- **Ask it to look.** Text can be valid and still look wrong. Ask for a storyboard before you accept a scene.
- **One idea for each scene.** Short scenes are easier to get right, and you can join them later.
- **Say who it is for.** "For someone who has never seen a derivative" changes the result more than "make it good".
- **Watch it work.** Open the scene with `sifr studio scene.json`. The agent's changes show up in the page at once.
