# Work with an AI agent

A scene is text, and every command can answer in JSON, so an AI agent can write a scene, look at the result and correct it.

## In a coding agent

If your agent can run commands in a folder, [install Sifr](install.md) and tell it something like this:

```text
Read AGENTS.md in the sifr-engine folder. Then make scene.json: show why the
area of a circle is pi r squared. Run sifr check and sifr lint, look at the
picture from sifr storyboard, and fix what you see. Then export the video.
```

`AGENTS.md` is the complete guide to writing scenes, made for agents. This site has it as [one text file](../llms-full.txt).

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

The server only reads and writes inside that folder. It works on your computer; what your AI app sends to its own provider is up to that app.

## What helps

- **Ask it to look.** Text can be valid and still look wrong. Ask for a storyboard before you accept a scene.
- **One idea for each scene.** Short scenes are easier to get right, and you can join them later.
- **Say who it is for.** "For someone who has never seen a derivative" changes the result more than "make it good".
- **Watch it work.** Open the scene with `sifr studio scene.json`. The agent's changes show up in the page at once.
