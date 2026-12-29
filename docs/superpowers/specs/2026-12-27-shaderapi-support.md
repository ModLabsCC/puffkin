# ShaderAPI support

Status: idea from 2026-12-27. Nothing is built.

## Intent

Players with the Fabric mod [ShaderAPI](https://modrinth.com/mod/shaderapi) get the server's shader pack without a plugin. Today a server needs [ShaderAPI-Paper](https://github.com/ModLabsCC/ShaderAPI-Paper) (MIT) for that.

## Protocol

Read from the source of the Paper plugin. The mod itself was not checked, and neither were its different versions.

| Channel | Direction | Payload |
| :-- | :-- | :-- |
| `shaderapi:request_shader_url` | Client to server | Ignored by the plugin |
| `shaderapi:receive_shader_url` | Server to client | Three strings: URL, SHA-1 as hex, server group |
| `shaderapi:status_response` | Client to server | The status as UTF-8 text without a length |

The plugin answers each request with one pack from its settings and hashes that file once at the start. The server group is a free text setting. What the mod does with it has to be looked up.

## Direction

- Resource packs already work like this: `crates/puffkin-core/src/net/java/resource_packs.rs` finds the files in a folder, hashes them when they change and serves them over HTTP from the Java port. A `shader_packs/` folder can use the same code, with another check than `pack.mcmeta`.
- Resource packs and shader packs can have the same file name, so shader packs need their own path in the URL.
- Players without the mod never send a request, so they cost nothing.
