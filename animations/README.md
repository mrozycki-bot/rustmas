Rustmas Animations
==================

This directory provides some starting animations for you to display on
your tree. 
Animations for Rustmas are provided in a form of plugins. They can be added, removed
and modified in place even while Web API is running. We recommend that you
build the starting plugins using the provided script:

```
rustup target add wasm32-wasip2
cargo install --path animation-wrapper
cd animations
./build_all.sh
```

This will build, package and gather all the starting plugins under `target/animations/`
in the root of the Rustmas repository. You can then point your Web API to
that directory by setting `plugin_path` in `Rustmas.yaml` to `target/animations/`.

Web API does not scan the directory on its own. After the first build, or after
adding more plugin files to it, open the WebUI, go to Settings, Animations, and
press *Refresh list*.


Docker
------

In case you're running Rustmas under docker (see [`docker/README.md`](../docker/README.md)),
the animations will already be built for you. You only need to press
*Refresh list* as described above.


Your own animations
-------------------

The recommended way to create your own animations is to make a copy of the `animation-template`
crate in the root of this project, make appropriate changes to the code and the manifest file,
and then package it using the provided `crabwrap` utility, which you can install with:

```
cargo install --path animation-wrapper
```

Running this utility will produce a `.crab` file, which can then be installed through the WebUI
by going to Settings, Animations and uploading the file through the form at the top of the list.

Translations of an animation are Fluent files in its `locales/` directory, one per language
(`locales/pl.ftl`), which `crabwrap` checks and packs into the `.crab` file. See
`animation-template/locales/pl.ftl` for the names of the messages.