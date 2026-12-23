# Odezva

Odezva is a full-wave electromagnetic field simulator. You describe a
physical problem as a project: materials, geometry, sources and the results
you want. Solvers for one, two and three dimensions run it, the 2D and 3D
ones also on a GPU, and return fields, S-parameters, far fields and more.
Projects carry no numerics of their own, so the same project can run on
any solver that supports it.

Odezva is a project editor, a job service and a web GUI. Everything the GUI
does goes through public HTTP APIs, so scripts and AI agents can drive it
the same way, also over MCP.

## Documentation

[The book](book/src/introduction.md) covers everything: getting started,
every part of a project, how each solver works, jobs and results, the APIs,
and the design behind it all. To read it in a browser, run
`mdbook serve book`.

## From the author

Building a fully working full-wave EM simulator has long been a dream of
mine. I studied the theory of computational electromagnetics and taught
myself to implement FDTD, and Odezva grew out of that earlier work.

As a PhD student I can still use commercial EM simulators for free, but
that will end soon. I want a tool of my own: one that is free to use, and
one that gets past the limitations I have run into with other simulators.

A simulator with the features real development and research need is
usually the work of a whole team over many years. AI agents now let me
build it, so far alone, in a reasonable time.

## License

Odezva is licensed under the
[PolyForm Noncommercial License 1.0.0](LICENSE.md): free for noncommercial
purposes only. Any commercial use needs a separate license from the author.
See [License](book/src/license.md) in the book for details.
