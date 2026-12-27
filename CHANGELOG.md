# Changelog

## 0.29.6 (2026-12-27)

### Fixes

- **auth:** renew an account's sign-in once at a time ([4349658](https://github.com/scottmallinson/chief.ai/commit/43496586f592097b867953b41f9dd2b9fd18159f))

### Performance

- **integrations:** read connected tools at the same time ([51fa85a](https://github.com/scottmallinson/chief.ai/commit/51fa85a3e2fbadf55d465ddd34b4c4054ee2873b))

## 0.29.5 (2026-12-26)

### Fixes

- **integrations:** read past 25 meetings and tickets, and say when a list is cut ([a470277](https://github.com/scottmallinson/chief.ai/commit/a470277016cc6922e3686bcbac8b9f2eeb8432fd))
- **agent:** start the routing model again when it stops ([7936c23](https://github.com/scottmallinson/chief.ai/commit/7936c236c9bd1ad350a20de1ec71b6934a1a4bf5))
- **auth:** keep tokens out of a failed Microsoft sign-in message ([b66b28e](https://github.com/scottmallinson/chief.ai/commit/b66b28e3b014901433125843745ccd9c41ed84f0))

## 0.29.4 (2026-12-26)

### Fixes

- **agent:** name the right next meeting ([d34c786](https://github.com/scottmallinson/chief.ai/commit/d34c786e55e7967cd161f7e636d69430dc22ff9a))

## 0.29.3 (2026-12-26)

### Performance

- **agent:** start answering follow-up questions in half the time ([c9ce2ab](https://github.com/scottmallinson/chief.ai/commit/c9ce2ab77d1ed0da706ecf660fce53f3a05fa48b))

## 0.29.2 (2026-12-26)

### Fixes

- **agent:** look things up when the model only says it would ([20ea525](https://github.com/scottmallinson/chief.ai/commit/20ea52500b0e3cec9604aef873d27315de7664ad))

## 0.29.1 (2026-12-26)

### Fixes

- **integrations:** check every downloaded model against its fingerprint ([ecd4a66](https://github.com/scottmallinson/chief.ai/commit/ecd4a661a0c7ccf73af1b5cf1d61cdc43a4d4b3e))

## 0.29.0 (2026-12-26)

### Features

- **agent:** add Stop and New chat to the conversation ([3930225](https://github.com/scottmallinson/chief.ai/commit/39302251986af270f0ebb4694556e82d5982ee72))
- **ui:** keep the rest of Chief working when one screen fails ([e30ef43](https://github.com/scottmallinson/chief.ai/commit/e30ef43802409d230faa2ec368a22f299ea5ef26))

## 0.28.5 (2026-12-26)

### Fixes

- **agent:** lock the local model so other programs and web pages cannot use it ([aae43ae](https://github.com/scottmallinson/chief.ai/commit/aae43ae01b0831d8677ebf3579471c4d34f7acdb))

## 0.28.4 (2026-12-25)

### Fixes

- **agent:** finish a download that only needed its last step ([563cbfd](https://github.com/scottmallinson/chief.ai/commit/563cbfdd0b28a0668471f5bd24a45aecf38bba2a))
- **corpus:** roll the journal up once a day and keep what the user wrote ([94bd71e](https://github.com/scottmallinson/chief.ai/commit/94bd71e62345b404d94f20fbe67a65516939cc03))

### Performance

- **corpus:** let the folder watcher sleep until something is saved ([05c81a1](https://github.com/scottmallinson/chief.ai/commit/05c81a1a931451e95dec4c17bc8b23709e426502))
- **daemon:** start the engine only for work that asks the model something ([8992d96](https://github.com/scottmallinson/chief.ai/commit/8992d964dc0b98248bb100e62f413ed56130de62))

## 0.28.3 (2026-12-25)

### Performance

- **agent:** reuse prompts and guess repeated words in the engine ([8f3ceb8](https://github.com/scottmallinson/chief.ai/commit/8f3ceb8eaf54b68d34f4aefbc3d634a5e9629cef))

## 0.28.2 (2026-12-25)

### Fixes

- **integrations:** read the calendar on the user's own clock, whole week included ([b7eecb3](https://github.com/scottmallinson/chief.ai/commit/b7eecb3d0938ae4cbf48cbf1f0f4ea4edc9d893f))
- **integrations:** place subscribed-calendar meetings as calendar apps do ([5765459](https://github.com/scottmallinson/chief.ai/commit/5765459d67ba92ef477e8bb6ad2d3b1241501e8b))

## 0.28.1 (2026-12-22)

### Fixes

- **agent:** say a service is not connected in code when a routed question names it ([1f7ec7f](https://github.com/scottmallinson/chief.ai/commit/1f7ec7f25b9da639f8f2c4ef13e0eecec5f35a1d))

## 0.28.0 (2026-12-09)

### Features

- **agent:** hand the model overlaps, gaps and time in meetings worked out in code ([e24c74a](https://github.com/scottmallinson/chief.ai/commit/e24c74ab1f067e2b70c6a5f22b3d175a11dd7f8d))

## 0.27.1 (2026-12-09)

### Performance

- **agent:** hold the engine's prompt cache to 256 MB ([28585aa](https://github.com/scottmallinson/chief.ai/commit/28585aa4206c116795c221861617e1d544fbc317))

## 0.27.0 (2026-11-26)

### Features

- **agent:** count Jira issues with a linked blocker in code for the overview ([973d264](https://github.com/scottmallinson/chief.ai/commit/973d264ef0ce9c0dcc18b13074185f738456b712))
- **agent:** report a blocked status as a status when nothing has a linked blocker ([1c4864a](https://github.com/scottmallinson/chief.ai/commit/1c4864a1ae1f363d8a11836e6278a2cfa9361140))
- **agent:** show every open Jira line and say nothing is blocked when none is ([c68f7b4](https://github.com/scottmallinson/chief.ai/commit/c68f7b42169d4986c943ecf368e3f76a709f5f94))
- **agent:** do the date arithmetic and carry the category on Jira overview lines ([8418d07](https://github.com/scottmallinson/chief.ai/commit/8418d078e03b6504a0a8455dd541143035012daa))
- **agent:** show due date and blockers on Jira lines in the work overview ([45e321c](https://github.com/scottmallinson/chief.ai/commit/45e321c42bffb12d83f36b09339e1d1d5e7145fe))

## 0.26.2 (2026-11-11)

### Fixes

- **corpus:** keep earlier briefs listed when the index cannot be refreshed ([e3a344c](https://github.com/scottmallinson/chief.ai/commit/e3a344c9e0c57c1bc9e0046e4033ffcb4dca0516))

## 0.26.1 (2026-10-28)

### Fixes

- **tauri:** stop setting a publisher so the Windows installer can upgrade ([3e2aa30](https://github.com/scottmallinson/chief.ai/commit/3e2aa306bb9266de948b26ff3a084ae686fcd5bf))

## 0.26.0 (2026-10-28)

### Features

- **agent:** report what is assigned to the people listed in team.md ([8bb1443](https://github.com/scottmallinson/chief.ai/commit/8bb14432cd1fbe819aa14cd0442aa9864e85fdbd))

## 0.25.0 (2026-10-28)

### Features

- **agent:** say what moved, what is blocked and whether it will make its date ([5323116](https://github.com/scottmallinson/chief.ai/commit/532311685582db66823ce505cae446da1e8790e6))
- **agent:** report what is assigned across GitHub, Jira and Linear ([9f39c27](https://github.com/scottmallinson/chief.ai/commit/9f39c27d6fdc5e2312b94abc35237f3618dc1425))

## 0.24.0 (2026-10-28)

### Features

- **tauri:** draw the installers in the Chief design system ([04ba574](https://github.com/scottmallinson/chief.ai/commit/04ba574c067bb37e98ac1b6cff345b40b41f0d66))

## 0.23.0 (2026-10-28)

### Features

- **agent:** draft review requests only when the user turns it on ([f0db155](https://github.com/scottmallinson/chief.ai/commit/f0db1558f23e7a38f0f16615a0e74fec67c55aa9))

## 0.22.0 (2026-10-28)

### Features

- **agent:** show what the people you manage merged and have open before each meeting ([41182c3](https://github.com/scottmallinson/chief.ai/commit/41182c3405316e39827c5cee5f68d39b47999078))

## 0.21.0 (2026-10-28)

### Features

- **agent:** read /team by the people the user manages, not only by repository ([60748c2](https://github.com/scottmallinson/chief.ai/commit/60748c200221f7429ddc7c5fb5d515313a35da5a))
- **agent:** list pull requests waiting on review across repositories you choose ([15bf670](https://github.com/scottmallinson/chief.ai/commit/15bf670bb76a1a2fb20be6061139c941e5e8a5f9))

## 0.20.0 (2026-10-27)

### Features

- **agent:** show how people.md is written in a commented example ([c643ae8](https://github.com/scottmallinson/chief.ai/commit/c643ae8e982d6af7f766bb9e121e3d9fa56136c5))
- **agent:** name who is in a meeting from the people the user confirmed ([bbe9a3f](https://github.com/scottmallinson/chief.ai/commit/bbe9a3ff3aa77b67d793ee25a5ee3c21f7c5a72d))

## 0.19.0 (2026-10-27)

### Features

- **agent:** suggest who is who across the tools in a file the user owns ([8c19a81](https://github.com/scottmallinson/chief.ai/commit/8c19a81a513961c7ff5bbbcf5d17de30e55871b3))

## 0.18.0 (2026-10-27)

### Features

- **agent:** say what has happened since a recurring meeting last ran ([2e6b348](https://github.com/scottmallinson/chief.ai/commit/2e6b3488313abcef8508bea1aa7321c50ffcbf5b))

## 0.17.0 (2026-10-27)

### Features

- **agent:** say what is holding up the user's open pull requests in answers ([d5ad891](https://github.com/scottmallinson/chief.ai/commit/d5ad891c67cdfb1e103bc9ed5eb9bd9185ce8db6))
- **integrations:** say what is holding up the user's own pull requests ([8167068](https://github.com/scottmallinson/chief.ai/commit/81670685f8d4553450981a3945060c9f66417bac))

### Fixes

- **agent:** list a period's merged pull requests in full ([019aab9](https://github.com/scottmallinson/chief.ai/commit/019aab98e1e66116c383bbe39ee8185f49a781c7))

## 0.16.1 (2026-10-27)

### Fixes

- **agent:** keep the work overview tool in the connected-only offer ([d0e26b0](https://github.com/scottmallinson/chief.ai/commit/d0e26b077f04fec0ba114d465910f5f03e984273))
- **agent:** offer only the tools of services the user has connected ([99da894](https://github.com/scottmallinson/chief.ai/commit/99da894e43bd26e7775f12cb55d0b64dd651cba3))

## 0.16.0 (2026-10-26)

### Features

- **agent:** draw the brief and standup from every connected source, in full ([73e186d](https://github.com/scottmallinson/chief.ai/commit/73e186df30ca5a2444852231c4a884befce0846e))

### Fixes

- **agent:** look back as far as the question asks ([6449985](https://github.com/scottmallinson/chief.ai/commit/6449985c1e8107202bc3982b82a0e8b850df8b9b))
- **agent:** answer prioritise, yesterday and standup questions from live work ([6e47899](https://github.com/scottmallinson/chief.ai/commit/6e47899a0e0981a2c04c6530eeb15db7bf960bdf))

## 0.15.0 (2026-10-26)

### Features

- **agent:** keep the model on the CPU on Windows and Linux until the graphics card is switched on ([0b5ea5a](https://github.com/scottmallinson/chief.ai/commit/0b5ea5af3170e0fca0fc51d61091a9487357919c))

## 0.14.2 (2026-10-23)

### Fixes

- **agent:** read review requests live and refresh the header sync time ([f0e297f](https://github.com/scottmallinson/chief.ai/commit/f0e297f8a0443193592f7d127aa5a073625fdfba))

## 0.14.1 (2026-10-21)

### Fixes

- **agent:** keep the engine off the GPU by default on Windows ([927e5cf](https://github.com/scottmallinson/chief.ai/commit/927e5cf5ea6719ea2a92c646332ec3869cba0ed6))
- **agent:** keep the embedding server off the GPU ([358469f](https://github.com/scottmallinson/chief.ai/commit/358469f8f487590caafbcb2e7d1a430fe7f494f7))

## 0.14.0 (2026-10-21)

### Features

- **agent:** run Gemma 4 E2B on both tiers with the router on ([a07bcb5](https://github.com/scottmallinson/chief.ai/commit/a07bcb52ad604b858785df13572b782cae7b0a7b))
- **agent:** write a short day's brief in code instead of asking the model ([d5f6a93](https://github.com/scottmallinson/chief.ai/commit/d5f6a93aba7db18a64cdccb167612dda1b74ce5a))
- **agent:** check a brief against everything the material shows, not only times ([4a7a11a](https://github.com/scottmallinson/chief.ai/commit/4a7a11ace6d4e644a5914fa1090af1a5e4704d6e))
- **agent:** answer a read that found nothing in code, before the engine starts ([2076f85](https://github.com/scottmallinson/chief.ai/commit/2076f8537ca8527d05b5e25695bdda0d5b5e6b6f))
- **agent:** never file a brief that names a time, number or person the material lacks ([477ea7b](https://github.com/scottmallinson/chief.ai/commit/477ea7ba96dec3a1f7162724f5d0d27283545d01))
- **agent:** route review requests and day ranges by meaning ([c14e64a](https://github.com/scottmallinson/chief.ai/commit/c14e64a77ec3c67ede2e8d705a6550a6dc650d45))
- **agent:** pick the GitHub view by meaning when routing ([06aa136](https://github.com/scottmallinson/chief.ai/commit/06aa1367846c13731e53886c1f9be75c8133ef5e))
- **agent:** route a question to its source by meaning, behind an env switch ([4029c16](https://github.com/scottmallinson/chief.ai/commit/4029c16f9127b3c16dcea6a0149996dba6f0caba))

### Fixes

- **agent:** stop filing a cut-off brief, name attendees once, route open pull requests ([43a67e6](https://github.com/scottmallinson/chief.ai/commit/43a67e65973bd04db1561225801f24d11c7cbabe))

## 0.13.2 (2026-10-16)

### Fixes

- **agent:** restate the question after a tool result and block answers that only describe it ([cf85b3a](https://github.com/scottmallinson/chief.ai/commit/cf85b3aad6ff023c2c0e1834070f499943b1b401))

## 0.13.1 (2026-10-16)

### Fixes

- **agent:** run a tool call the model writes as text and block answers that point at nothing ([e798eb6](https://github.com/scottmallinson/chief.ai/commit/e798eb6ba127f55fa92c2038f799466ee01a33a0))

## 0.13.0 (2026-10-16)

### Features

- **daemon:** recount the facts once a day after the first count ([cfe4b16](https://github.com/scottmallinson/chief.ai/commit/cfe4b1604482dd6dfe9c07c5bb80e921459e2371))
- **agent:** draft review requests from counted facts the user can edit ([920b15c](https://github.com/scottmallinson/chief.ai/commit/920b15c632fca09f66b1dcc9cae5662b487a7e51))

## 0.12.1 (2026-10-16)

### Fixes

- **tauri:** stop a leftover engine before the Windows installer copies files ([727dfbf](https://github.com/scottmallinson/chief.ai/commit/727dfbfd591266c801d38c3199bb244739299042))

## 0.12.0 (2026-10-16)

### Features

- **tauri:** ship GPU builds of the engine — Metal and Vulkan ([a0aabe6](https://github.com/scottmallinson/chief.ai/commit/a0aabe62cb0613f14215fc7e99ddf9e25d75a0be))

### Fixes

- **tauri:** start the engine in the directory that holds its backends ([9da34ff](https://github.com/scottmallinson/chief.ai/commit/9da34ff4f7052a61fc3d7c941e212278cbaa307c))

## 0.11.0 (2026-10-16)

### Features

- **agent:** cut an invented greeting name out of a draft instead of refusing it ([60b526e](https://github.com/scottmallinson/chief.ai/commit/60b526e1de4914baac2efc40cba5ce192087a041))
- **agent:** ground review-request drafts in the people and messages tied to the item ([4ee67a0](https://github.com/scottmallinson/chief.ai/commit/4ee67a0469d8d783fc8e6124a8fedb57dd26546a))
- **agent:** count the writing style instead of asking the model to describe it ([eaa6aae](https://github.com/scottmallinson/chief.ai/commit/eaa6aaed2c4a42cf495bffa92641c44792d8e0be))

### Fixes

- **agent:** accept only names the draft was given, never ones found in a kept example ([0d2c5bf](https://github.com/scottmallinson/chief.ai/commit/0d2c5bfe9dc201c0f12d703c6cb07f7bc4f20a44))

## 0.10.0 (2026-10-06)

### Features

- **agent:** brief the next three meetings and write the brief again as the day moves ([9721a54](https://github.com/scottmallinson/chief.ai/commit/9721a54ff566c47593cedda786c7a30345126b6b))

### Fixes

- **repo:** pin the scenario briefs to the morning so the runner's clock cannot fail them ([dfff233](https://github.com/scottmallinson/chief.ai/commit/dfff233e8de391ce457e88bac134724e1a8ede8a))
- **ui:** leave the setup screen by itself when the engine was loading at launch ([f5320ae](https://github.com/scottmallinson/chief.ai/commit/f5320ae7f577d19488a515124ac43bbc19f5922e))

## 0.9.0 (2026-10-06)

### Features

- **agent:** run the light tier on Qwen3 1.7B and fix the standup request ([a9e9d36](https://github.com/scottmallinson/chief.ai/commit/a9e9d364bc3a2fc35c4bd09d72c60a32a88b05a6))

## 0.8.1 (2026-10-06)

### Fixes

- **agent:** let a Monday stand-up see the previous week's work ([800d18f](https://github.com/scottmallinson/chief.ai/commit/800d18fd55e36acb12c407eeafc760f0b5050063))
- **agent:** stop a looping model filling the brief with one list ([24681b0](https://github.com/scottmallinson/chief.ai/commit/24681b08bdb8b577a380b78fa54cda1a8009a4b7))
- **daemon:** get the brief and the calendar right at the edges of a day ([56c34f2](https://github.com/scottmallinson/chief.ai/commit/56c34f27b893fe9d90b13d340ec72584eb1c8102))
- **corpus:** write a file whole or not at all ([a6621f6](https://github.com/scottmallinson/chief.ai/commit/a6621f6a6a35f7c6bde45d45750b99e1103eb9a7))
- **ui:** move to the new day when the window outlives midnight ([a3c44f1](https://github.com/scottmallinson/chief.ai/commit/a3c44f12f5fcb3f1563dc3c659b1abd30073e802))

## 0.8.0 (2026-09-23)

### Features

- **ui:** draw scrollbars in the Instrument style ([8336d06](https://github.com/scottmallinson/chief.ai/commit/8336d063fc91d08e47e742dbfcb89f6e0dc6f7a2))

## 0.7.0 (2026-09-23)

### Features

- **tauri:** leave no working login entry behind when Chief is removed ([71cec72](https://github.com/scottmallinson/chief.ai/commit/71cec72476c8a72e451ec70b1b999018f7f5c9b5))
- **tauri:** open Chief at login, when the user asks for it ([bc47acd](https://github.com/scottmallinson/chief.ai/commit/bc47acd6c027f14af03d0b01625d9e63c91670ba))
- **tauri:** keep running in the tray when the window closes ([dfe5ffa](https://github.com/scottmallinson/chief.ai/commit/dfe5ffa0837b0aeeb06e106f254bf302bccad502))

## 0.6.0 (2026-09-16)

### Features

- **ci:** ship a Linux bundle again, and offer it on the site ([db1f34f](https://github.com/scottmallinson/chief.ai/commit/db1f34fed6970fc20ad62e41f865c2c205546acd))

## 0.5.0 (2026-09-14)

### Features

- **integrations:** read Jira and Confluence with a pasted API token ([ca3e5c0](https://github.com/scottmallinson/chief.ai/commit/ca3e5c086e9286e6b6bec8f626a2b28885739180))
- **integrations:** read Jira through Atlassian's MCP server ([6822535](https://github.com/scottmallinson/chief.ai/commit/68225357c7f8689c632b779fb8ae5f62826abd6b))
- **daemon:** ingest the work the log has to answer questions about ([a0c07ec](https://github.com/scottmallinson/chief.ai/commit/a0c07ec33ab0476f46ed6d39cbe6a3c688d208b2))
- **daemon:** make Refresh read the accounts, and say what it found ([94c1db9](https://github.com/scottmallinson/chief.ai/commit/94c1db93c5d86bfa2bbdcb2186dba34d72e049c8))

### Fixes

- **deps:** take the patched fast-uri and js-yaml ([a43593b](https://github.com/scottmallinson/chief.ai/commit/a43593b617c9525889480235f1d95fbb54c37381))
- **integrations:** name a certificate failure rather than blaming the network ([801e40a](https://github.com/scottmallinson/chief.ai/commit/801e40aa10b8dfd96c3aa60dcb38aa05bc59cf59))
- **integrations:** say why Atlassian could not be reached, and name Chief ([2fd5c33](https://github.com/scottmallinson/chief.ai/commit/2fd5c3363f441be6374027c3828b2a378cb8460d))
- **ui:** line a connected account's button up with its field ([598a469](https://github.com/scottmallinson/chief.ai/commit/598a469e47b32463541cdab98cf1f53ad35d56f9))
- **auth:** say what happened when a second account is added ([cea5058](https://github.com/scottmallinson/chief.ai/commit/cea505884436c549f60ff42e911da7605f88306b))
- **agent:** stream the brief, so silence means silence ([011c407](https://github.com/scottmallinson/chief.ai/commit/011c407dd96aee7ec5ad15a3a70206cb266f4359))
- **agent:** stop the brief being handed a list of dates to echo ([61d40ea](https://github.com/scottmallinson/chief.ai/commit/61d40ea7e6bc21fcd6515f89a15ebc3086144677))
- **ui:** keep a work-log row inside the card it is in ([2949617](https://github.com/scottmallinson/chief.ai/commit/2949617d73ec410918a1e6887c602d6f99775019))
- **agent:** say what is missing rather than letting the model invent it ([d9c4222](https://github.com/scottmallinson/chief.ai/commit/d9c4222140020aea7cfcf45ee0bf56ceecf21802))
- **auth:** open GitHub with the code already in it ([f327c5c](https://github.com/scottmallinson/chief.ai/commit/f327c5cf938c44862baba87a6180e5509f4f2bba))
- **auth:** let this machine say which OAuth registration to sign in with ([3ee5f67](https://github.com/scottmallinson/chief.ai/commit/3ee5f678ecca2891ce8e028b46bdf9ade419126b))
- **agent:** answer with what happened, not with the word for its state ([dfbe45d](https://github.com/scottmallinson/chief.ai/commit/dfbe45d090ce0cc64979a70fc854b9b44b87a26c))
- **agent:** route the questions Chief itself suggests ([ca657f6](https://github.com/scottmallinson/chief.ai/commit/ca657f6c9c93c2160ebcbffc8664fef98738bf0f))
- **daemon:** stop the background pass failing silently ([0505335](https://github.com/scottmallinson/chief.ai/commit/050533572ca0c9737614212089102231cfd3854a))
- **ui:** keep today reachable, so a brief can always be asked for ([dc126b8](https://github.com/scottmallinson/chief.ai/commit/dc126b8dde5bfed283c97726f6ecd283c0e4203b))

## 0.4.0 (2026-09-03)

### Features

- **agent:** give the prompt path a seam, without a capability flag ([31cd9d3](https://github.com/scottmallinson/chief.ai/commit/31cd9d33d76cf9fdf960957e6cef22a57c5bf45a))
- **agent:** cap the chat prompt, and measure the figure the target meant ([7d8bbf3](https://github.com/scottmallinson/chief.ai/commit/7d8bbf335e0e67f7a690dc84bdace29a8b64868d))
- **agent:** say where an answer came from, in words Rust wrote ([798589a](https://github.com/scottmallinson/chief.ai/commit/798589ac8d681c33c9f91a2e92798d230ca465e2))
- **corpus:** roll old work into a monthly journal, deleting nothing ([87a1510](https://github.com/scottmallinson/chief.ai/commit/87a1510f4e28a89f004649ba658e28684fdb540b))
- **ui:** let the feed open the thing an entry is about ([cd58712](https://github.com/scottmallinson/chief.ai/commit/cd58712005903d46d26d5febb7e5346cc40f4d2c))
- **tauri:** restrict the local data directories to their owner ([6be8c1c](https://github.com/scottmallinson/chief.ai/commit/6be8c1c32fc984a3888d6d0b1ed393ce8da7c695))
- **ui:** say how fresh each connection is, and which one needs you ([8b997b6](https://github.com/scottmallinson/chief.ai/commit/8b997b603f8d7f5ebe2013f79e98c47121b80833))
- **daemon:** take the pass interval from settings, and read two clocks ([b6632ab](https://github.com/scottmallinson/chief.ai/commit/b6632ab722da4197c8b747217bdfb34de34cddb4))
- **daemon:** ingest deterministically, and record what each account is doing ([c812eb6](https://github.com/scottmallinson/chief.ai/commit/c812eb6e6d415040c0a6add8438cac3c8058123c))
- **agent:** answer read questions from the work log, not the network ([a2ead2e](https://github.com/scottmallinson/chief.ai/commit/a2ead2eb11c08b234c89b3a02af81f1158f31c8f))
- **db:** structure the work log and index it for search ([2a1ccd8](https://github.com/scottmallinson/chief.ai/commit/2a1ccd8e24f31999cb9537055cde6d37e7313dec))
- **agent:** answer the question the composer has been offering all along ([4dc0d6d](https://github.com/scottmallinson/chief.ai/commit/4dc0d6d77354d757af3fc405f257fe98d7c38c7f))
- **integrations:** read what Linear says is assigned to you ([69146dc](https://github.com/scottmallinson/chief.ai/commit/69146dccc249ba2b6b488c3f806c76d43f15e360))
- **corpus:** read a calendar the user subscribed to, with nothing to register ([3889248](https://github.com/scottmallinson/chief.ai/commit/388924844e72aa77ac1369ae37240f22682f7dab))
- **db:** notice the file the user edited in their own editor ([58d5a21](https://github.com/scottmallinson/chief.ai/commit/58d5a216bbc73ede2b0b2c7efa00530e5f14e9b5))
- **agent:** draft the thing before the user asks, and send none of it ([f8aed24](https://github.com/scottmallinson/chief.ai/commit/f8aed249e9e0e6de433a2db08920884ddecc4c27))
- **agent:** seed the profile from the user's own work, with their consent ([1687dfc](https://github.com/scottmallinson/chief.ai/commit/1687dfcd0b848aaa108a07d6d37c2ee366dfef97))
- **agent:** answer the questions this machine already knows, without a model ([e0d238e](https://github.com/scottmallinson/chief.ai/commit/e0d238e99266391563332592764fafe61ea78965))
- **ui:** put the brief on screen, and move chat into a drawer over it ([deaf9fb](https://github.com/scottmallinson/chief.ai/commit/deaf9fb875cb05e5fc1ce1513ef096f37b5333a5))

### Fixes

- **integrations:** make disconnecting an account delete its data ([8083e93](https://github.com/scottmallinson/chief.ai/commit/8083e93f42e78f299a0c7b22f7b5e5e964ebd34b))
- **ui:** stop a regex lookbehind opening the app as a white screen (#59) ([fb50b0d](https://github.com/scottmallinson/chief.ai/commit/fb50b0de02e1ae12a293c65d8b811006d9c484fa))
- **agent:** stop a long answer being killed, and thrown away, at five minutes ([93ee3b0](https://github.com/scottmallinson/chief.ai/commit/93ee3b0d1305d2d549f77bda58df1756224a5f25))

## 0.3.1 (2026-08-29)

### Fixes

- **ci:** build the macOS Intel bundle against an Intel engine ([2b59c65](https://github.com/scottmallinson/chief.ai/commit/2b59c6595bc9c5bc1a1ab3f15a1c3579a99c0720))

## 0.3.0 (2026-08-29)

### Features

- **agent:** write the day's brief without asking a model to plan it ([0c6447e](https://github.com/scottmallinson/chief.ai/commit/0c6447e52c36b5ef4440d0b134f5fd28ce182411))
- **db:** keep the corpus in a folder the user can open ([26cd9a7](https://github.com/scottmallinson/chief.ai/commit/26cd9a7b2bc5a3951bb8b2e1ac1ec097a163ae9d))
- **agent:** answer from the calendar and the inbox ([a61944a](https://github.com/scottmallinson/chief.ai/commit/a61944a0c4c96cb84520fa032c69550c8c82e2a3))
- **auth:** sign in to Outlook in the browser ([c06e8df](https://github.com/scottmallinson/chief.ai/commit/c06e8dfe06024bcb0dc519dd281f446678fd2335))
- **tauri:** let this machine say how fast it actually answers ([accb8c8](https://github.com/scottmallinson/chief.ai/commit/accb8c8ba491dd4c1e7db5020b5158b8c7b0c7be))
- **tauri:** give the model's memory back when nothing is using it ([036cb8f](https://github.com/scottmallinson/chief.ai/commit/036cb8f076d0be422108ef63bed0d9538fba4c92))
- **tauri:** download a model the machine can hold, and say which ([a39ce1d](https://github.com/scottmallinson/chief.ai/commit/a39ce1dd2c153b87fce065d534624f2cabdb1931))
- **tauri:** size the engine to the machine it is running on ([8635fce](https://github.com/scottmallinson/chief.ai/commit/8635fce52eb82bb6bcf5925358230bf92420718a))

### Fixes

- **agent:** leave a brief alone once somebody has edited it ([2202bee](https://github.com/scottmallinson/chief.ai/commit/2202bee12d4b79095bac8546939cd2a151361070))
- **agent:** tell the retry what it could not look up ([9d36c9b](https://github.com/scottmallinson/chief.ai/commit/9d36c9b66b78a480e40955babdd3994c78c14254))
- **agent:** shorten a tool result by dropping entries, not by cutting the text ([49f7868](https://github.com/scottmallinson/chief.ai/commit/49f7868c2fc16f0b5f7279f0f6eab981efb83a9b))
- **agent:** stop the token estimate under-counting what it most has to hold back ([dcd502b](https://github.com/scottmallinson/chief.ai/commit/dcd502bfaf64c6e4bb01d0db12b53824ce86c667))
- **agent:** charge tool results against the prompt budget, and say when an answer was cut ([5e1e67c](https://github.com/scottmallinson/chief.ai/commit/5e1e67c3685f591952d2cc98ee7fff91f9c1b8c0))
- **tauri:** say when the engine on our port is not ours to stop ([90c2157](https://github.com/scottmallinson/chief.ai/commit/90c2157bd274e93d613612fc9c2d1db5d17a6c42))
- **agent:** never send the model a prompt with no question in it ([04d225d](https://github.com/scottmallinson/chief.ai/commit/04d225df1704d8b6b6519ceba8c5957309cab5ea))
- **daemon:** keep the engine alive for as long as a pass takes ([86b273e](https://github.com/scottmallinson/chief.ai/commit/86b273eaf3f18c8ad2c132033689206cfb2524d9))
- **agent:** answer the question even when no tool fits it ([1f15c55](https://github.com/scottmallinson/chief.ai/commit/1f15c55d66ab2ab2a11c9dbb2999dd3416827c45))
- **agent:** answer with the model's own tool calling again ([1131db1](https://github.com/scottmallinson/chief.ai/commit/1131db16b730e686bb5da14c8534a77419012fd7))

## 0.2.0 (2026-08-28)

### Features

- **agent:** support Gemma tool retrieval ([e494f1f](https://github.com/scottmallinson/chief.ai/commit/e494f1fa061a7f5a54c54d1bec4b17dd3196873a))
- **ui:** list every connected account on the settings screen ([009ebb7](https://github.com/scottmallinson/chief.ai/commit/009ebb72419ed01675944d04e994b51d9e4b3cc1))
- **ui:** drive sign-in per account rather than per service ([21db814](https://github.com/scottmallinson/chief.ai/commit/21db81463fc4adc1db2020b4b1cbe0d1e78dd233))
- **db:** return the account a work log entry came from ([9b62297](https://github.com/scottmallinson/chief.ai/commit/9b622970685891a4fd08bef776238535ecbe3a8d))
- **agent:** answer about every connected GitHub account ([c991c14](https://github.com/scottmallinson/chief.ai/commit/c991c14c88df7e79fb8679e06de77c6486e13158))
- **daemon:** log work per account rather than per service ([94d25da](https://github.com/scottmallinson/chief.ai/commit/94d25da295cc2e9166ccd6c85cafe35c4d686aa6))
- **integrations:** take the service by name rather than per command ([6ba0dd5](https://github.com/scottmallinson/chief.ai/commit/6ba0dd5894380903c736bb96119fee877f2db162))
- **auth:** renew a credential once per account, not per service ([b323643](https://github.com/scottmallinson/chief.ai/commit/b323643fad61b2aad9be6255cd337aa4a97e447c))
- **auth:** describe a provider once, for the shared machinery ([9c904dd](https://github.com/scottmallinson/chief.ai/commit/9c904dd5009c3cae4a7a63955ca80d120be9c878))
- **db:** store one credential per connected account ([a9593b4](https://github.com/scottmallinson/chief.ai/commit/a9593b42d4b900348a221f600d9c831afe034423))
- **db:** hold many labelled accounts per service ([c3962bd](https://github.com/scottmallinson/chief.ai/commit/c3962bd40083229a26e658b23997b561500232f0))
- **auth:** add the loopback redirect listener ([b035d25](https://github.com/scottmallinson/chief.ai/commit/b035d255cc195967fb47889329debed617c47fee))
- **auth:** add PKCE verifier and state nonce ([0c6dd1c](https://github.com/scottmallinson/chief.ai/commit/0c6dd1cc531cf270dd736318ac1cdbc9f2c763d1))

### Fixes

- **repo:** follow the renamed package in the release version bump ([cfe91d0](https://github.com/scottmallinson/chief.ai/commit/cfe91d0b8b203fef8c516b93304114e8918258c8))
- **tauri:** quote the engine instead of guessing why it stopped ([d8bcf24](https://github.com/scottmallinson/chief.ai/commit/d8bcf24a0f0dc403767962a7752dee69dd54337c))
- **agent:** merge adjacent turns for Gemma templates ([20836b4](https://github.com/scottmallinson/chief.ai/commit/20836b4c4bf51d07f85b8893166f2c1477c821e9))
- **ui:** stop a long account name crowding out its own field ([d730df4](https://github.com/scottmallinson/chief.ai/commit/d730df4b02259597980582b4fb874953176734ad))
- **repo:** find toolchains in Git hooks ([6359876](https://github.com/scottmallinson/chief.ai/commit/63598763aa1a49e853f15f149ba97ad4107a5a2a))
- **ui:** put a refused account name back ([7dde80b](https://github.com/scottmallinson/chief.ai/commit/7dde80b79c513d71d336e46a877b53662ae053fb))
- **ui:** let an abandoned sign-in be given up on ([a3cc5cd](https://github.com/scottmallinson/chief.ai/commit/a3cc5cda435127f8966ebd4e2d79784c91926277))
- **ui:** stop a rename swallowing the click that ended it ([718a7ae](https://github.com/scottmallinson/chief.ai/commit/718a7ae412d283ef4cc3360bbb5c4e45f16429e3))
- **ui:** declare the fields a work log entry actually carries ([32c206d](https://github.com/scottmallinson/chief.ai/commit/32c206d1504ac9ccca13d4d09e349b63448f8bce))
- **integrations:** say what happened when a service is unknown ([7459049](https://github.com/scottmallinson/chief.ai/commit/7459049574aba984ee4ac30d223a56f40c6f0d0a))
- **daemon:** let one account's failure be its own ([47b74f4](https://github.com/scottmallinson/chief.ai/commit/47b74f404b1d10ecf7b9743a34d192c47392bb6c))
- **integrations:** adopt the account an upgrade left behind ([deea4ed](https://github.com/scottmallinson/chief.ai/commit/deea4edb913f537eb50f3d2e0627f31db7b983b2))
- **ui:** call the account-first integration commands ([a531d7e](https://github.com/scottmallinson/chief.ai/commit/a531d7e27b5c115160a7ca53053436e1239a339f))
- **db:** keep unattributed work log entries inside the dedupe index ([23e778c](https://github.com/scottmallinson/chief.ai/commit/23e778c61e1202ee4863bc79e6cf8c315195b4c9))
- **auth:** say what the sign-in redirect actually reported ([23741ae](https://github.com/scottmallinson/chief.ai/commit/23741ae60dc6b9660fe93193707a917eb2980f44))
- **auth:** answer every redirect connection at once ([dc734d8](https://github.com/scottmallinson/chief.ai/commit/dc734d8e1846a3374bd2cc131777062d80f08fa3))
- **auth:** make oauth module public to unblock clippy ([cf9a9ce](https://github.com/scottmallinson/chief.ai/commit/cf9a9ceda541cf80234a332391899cf2d6691036))
