# Questions and problems

## Do I need to know how to program?

No. You write a list of objects and what happens to them. The [editor](editor.md) can do most of it with the mouse. For graphs and movement along a path you write short formulas such as `x^2`.

## Do I need LaTeX for formulas?

No. Sifr draws them itself. It understands the most common TeX; [Formulas](../reference/formulas.md) has the list.

## May I sell the videos I make?

Yes. The licence covers the program, and running it does not put your videos under it. Building Sifr into a product of your own is another matter: read [the licence notes](https://github.com/Amiro17/sifr-engine/blob/main/LICENSING.md).

## Does it send anything over the internet?

No. Making videos and editing work without a network, an account or a key. Installing downloads the source code and its building blocks.

## My scene is not valid

Run `sifr check scene.json` and read three things: the code, the place and the hint. The most common causes are:

- a comma missing or left over, which JSON does not allow;
- a single backslash in a formula: write `\\frac`, not `\frac`;
- a clip that ends after its step: make the step longer or the clip shorter;
- two things with the same `id`, for example an object and a clip.

[Problem codes](../reference/problems.md) lists them all.

## My object does not show

- Is it inside the frame? `sifr lint scene.json` finds things outside it.
- Is something drawn over it? Later objects cover earlier ones.
- Does it have a `create` clip? Then it stays hidden until that clip starts.
- A 3D object needs `view`, the id of a `view3d`.

## The video has no sound

Check that the scene has `audio`, that you did not use `--no-audio`, and that the format is not GIF.

## Exporting is slow

Use the installed `sifr`. `cargo sifr` in the source folder is a slower build meant for development. For a quick look, export smaller: `-s 960x540`.

## Where do I ask or report a bug?

[Open an issue](https://github.com/Amiro17/sifr-engine/issues) with the smallest scene that shows the problem. For a security problem, follow [the security notes](https://github.com/Amiro17/sifr-engine/blob/main/SECURITY.md) instead.
