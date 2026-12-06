# Plan: a mDNS service of the displays' own

**Status: proposed, not needed.** The hub finds displays without it.

Displays already announce an `_http._tcp` service named after
their host name (`Naming::announce` in `firmware/core/src/net.rs`); the hub
looks for those and asks each for `/api/state`, keeping only the ones that
answer like a display. This was tried on a network with three displays
running 0.1.0: all three were found.

What a service of their own would add: on a network with many web servers
(printers, routers, smart plugs), the hub would ask only displays, and a
search would not depend on every other device answering quickly. The hub
already looks for `_herald._tcp` too, so nothing changes on its side.

The change, in `Naming::announce`:

```rust
        mdns.add_service(None, "_http", "_tcp", 80, &[])?;
        // Lets the hub find displays without asking every web server.
        mdns.add_service(None, "_herald", "_tcp", 80, &[("version", ui::VERSION)])?;
```

The service is added once, on first announce, like `_http`; renaming the
host keeps it, since the instance name follows the host name. The TXT entry
`version` is not used by the hub yet; it could show the firmware version of
a display before asking it.
