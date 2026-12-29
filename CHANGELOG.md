# Changelog

## [0.8.0](https://github.com/Wysnard/lointain/compare/v0.7.0...v0.8.0) (2026-12-29)


### Features

* **look:** make cards stand out, and use the same few greys on every screen ([#229](https://github.com/Wysnard/lointain/issues/229)) ([0f6effd](https://github.com/Wysnard/lointain/commit/0f6effdd643ab5ed08040d635ad27fac7edec802))
* **agent:** run tasks on your own Codex ([#228](https://github.com/Wysnard/lointain/issues/228)) ([50c2a39](https://github.com/Wysnard/lointain/commit/50c2a39e64ecd00f0c7bdbf2a8845a72ef6e2146))
* **reports:** capture more crashes and failures in bug reports ([#227](https://github.com/Wysnard/lointain/issues/227)) ([4cc6a40](https://github.com/Wysnard/lointain/commit/4cc6a4061bf16288996fa294dba6454ae904b85f))
* **components:** add the welcome's wizard as a shared component ([#226](https://github.com/Wysnard/lointain/issues/226)) ([023b353](https://github.com/Wysnard/lointain/commit/023b353f6291aee04335cc0d66b2ae00c6c5e391))
* **welcome:** bring the website's landscapes, ring and serif to the first run ([#223](https://github.com/Wysnard/lointain/issues/223)) ([f5a55ee](https://github.com/Wysnard/lointain/commit/f5a55eecdd563c6543504143f1c713fea5c45de2))
* **private:** one dark look for private browsing, whatever your Spaces and Mac ([#219](https://github.com/Wysnard/lointain/issues/219)) ([51d6cc5](https://github.com/Wysnard/lointain/commit/51d6cc5740b63f9324b6cebc4829f64356fb65f7))
* turn Lointain dark in each Space's own colour, with the Mac or on its own ([#216](https://github.com/Wysnard/lointain/issues/216)) ([57ac549](https://github.com/Wysnard/lointain/commit/57ac5495ec9ad78857151949279e12346d722916))
* a light goes over the agent pill's words while it works ([#215](https://github.com/Wysnard/lointain/issues/215)) ([7002031](https://github.com/Wysnard/lointain/commit/7002031a275cc4614d5360d7cf683e0f172014a8))
* **settings:** split General into sections, give your agent its own page ([#214](https://github.com/Wysnard/lointain/issues/214)) ([dc5e7a2](https://github.com/Wysnard/lointain/commit/dc5e7a201760f73c04b319d8819775a03f3c97be))
* **history:** show the folders and Spaces you let go of on the History page ([#211](https://github.com/Wysnard/lointain/issues/211)) ([8a2b821](https://github.com/Wysnard/lointain/commit/8a2b821370ddd345b87aa200b5aa85af639beda4))
* pick a Space's own colour with one rainbow slider ([#210](https://github.com/Wysnard/lointain/issues/210)) ([c5b79c6](https://github.com/Wysnard/lointain/commit/c5b79c69754cf1cac8c402be028bd1bbb75533d3))
* **release:** offer a .dmg download, publish releases after assets ([a2c7c83](https://github.com/Wysnard/lointain/commit/a2c7c83d173c86a459061ce2bf071198da7c41f3))
* **ui:** give Lointain's own pages, menus and cards a soft tint of the Space's colour ([#213](https://github.com/Wysnard/lointain/issues/213)) ([6521eca](https://github.com/Wysnard/lointain/commit/6521ecad9472773ef6dc65b4277d9c57b99376af))
* **spaces:** open everything to do with a Space from its name ([#209](https://github.com/Wysnard/lointain/issues/209)) ([4ca875f](https://github.com/Wysnard/lointain/commit/4ca875f26a800834d996b8b06a09b5147df7d584))
* **history:** fold back-to-back visits, act per day, and navigate by keyboard ([#193](https://github.com/Wysnard/lointain/issues/193)) ([76642dc](https://github.com/Wysnard/lointain/commit/76642dc5b24b01aaa4e4a6f451dc4c39bdf676bd))
* **welcome:** set up your agent in the welcome ([#194](https://github.com/Wysnard/lointain/issues/194)) ([cd4c2df](https://github.com/Wysnard/lointain/commit/cd4c2df2d50195301f4d34659987f2f933e3b1c1))
* **reports:** send a report after a crash, and send feedback ([#191](https://github.com/Wysnard/lointain/issues/191)) ([b6400bd](https://github.com/Wysnard/lointain/commit/b6400bd9f2282a85abe74fdc639a10f55281e236))
* **menus:** right-click menus take the sidebar's colour and transparency ([#190](https://github.com/Wysnard/lointain/issues/190)) ([6f38527](https://github.com/Wysnard/lointain/commit/6f385274854632dae8840b34283c8d33ebce07d4))


### Bug Fixes

* **extensions:** stop the blink when an extension is added ([#232](https://github.com/Wysnard/lointain/issues/232)) ([b3bd148](https://github.com/Wysnard/lointain/commit/b3bd148e1ee527de68aecbccb5cf30a73881d513))
* **spaces:** start on the original profile after a Space was used last ([271b684](https://github.com/Wysnard/lointain/commit/271b684727885a5582eb2ceb6130e550f52d3c42))
* let one SIGTERM quit the whole app, Chromium included ([#231](https://github.com/Wysnard/lointain/issues/231)) ([026f0df](https://github.com/Wysnard/lointain/commit/026f0df2d023ba27da021a07f9853d2271b764b9))
* ⇧⌘T brings back the last thing that left, a folder or Space too ([#207](https://github.com/Wysnard/lointain/issues/207)) ([7b0d6e9](https://github.com/Wysnard/lointain/commit/7b0d6e91c621fc9cc9c7c6d468abb0e9336ef06f))
* show only this Space's recent pages on its start screen, with keys 1 to 6 ([#208](https://github.com/Wysnard/lointain/issues/208)) ([7cd76fa](https://github.com/Wysnard/lointain/commit/7cd76fa9dc4e18c69b84a6504249f30a149e0a89))
* **import:** read other browsers' history and bookmarks with their log, name what fails ([#206](https://github.com/Wysnard/lointain/issues/206)) ([4e4663f](https://github.com/Wysnard/lointain/commit/4e4663f91b3784efb1f7062bc71d5a086e48b48f))
* **ui:** take Rune's fixes for buttons, dialogs, the colour picker and checkboxes ([#205](https://github.com/Wysnard/lointain/issues/205)) ([e475289](https://github.com/Wysnard/lointain/commit/e47528929e82bb9979ad32bec8d61829e46d1be0))
* show a card's I-beam over a page instead of the arrow ([#204](https://github.com/Wysnard/lointain/issues/204)) ([b97c206](https://github.com/Wysnard/lointain/commit/b97c206ea57f8e9f28c7e079ed540448c9208e37))
* **ui:** stop text field focus blinking when clicked ([#201](https://github.com/Wysnard/lointain/issues/201)) ([4647cdf](https://github.com/Wysnard/lointain/commit/4647cdfe5163764a438efc69f7d8fc4d5f0c6f02))
* **history:** remove favicons of cleared sites from disk ([#196](https://github.com/Wysnard/lointain/issues/196)) ([3c6628b](https://github.com/Wysnard/lointain/commit/3c6628b138357fe345595e9156892cff93c74196))
* take Rune's fixes for file drags, cursor, swipes and drop marks ([#195](https://github.com/Wysnard/lointain/issues/195)) ([98fbbb1](https://github.com/Wysnard/lointain/commit/98fbbb142b61efa8c866abe35b14b4d9feaa8c81))


### Performance Improvements

* move favicon, window, and pill saves onto one ordered writer ([#200](https://github.com/Wysnard/lointain/issues/200)) ([8be70c0](https://github.com/Wysnard/lointain/commit/8be70c045127f133eab7a19779006f3bbfc07c69))
* **files:** watch config and extensions with OS events, not polling ([#199](https://github.com/Wysnard/lointain/issues/199)) ([79c8eb0](https://github.com/Wysnard/lointain/commit/79c8eb08a81c452d858d4871ba2a95345f65f8b4))
* **extensions:** read extension changes off the main thread ([#198](https://github.com/Wysnard/lointain/issues/198)) ([1e3f610](https://github.com/Wysnard/lointain/commit/1e3f610b8d6fa4a4b8768f329a7754d34a0a8ebd))
* **jars:** delete dropped space folders in the background ([#197](https://github.com/Wysnard/lointain/issues/197)) ([7e7ff7c](https://github.com/Wysnard/lointain/commit/7e7ff7c775fd48256cfaa201635f77ca583fcfe2))

## [0.7.0](https://github.com/Wysnard/lointain/compare/v0.6.0...v0.7.0) (2026-12-27)


### Features

* **keys:** move Space switching to ⌃⌘, add ⌃⌘1 to ⌃⌘9 ([#186](https://github.com/Wysnard/lointain/issues/186)) ([a7d203d](https://github.com/Wysnard/lointain/commit/a7d203de748a78c3d015254605218a95092fc273))
* **ui:** right-click menus take the colour of the Space ([#182](https://github.com/Wysnard/lointain/issues/182)) ([64da417](https://github.com/Wysnard/lointain/commit/64da417edc9514492c4e4d7b196aea3f31ea08ca))
* **sidebar:** keep a tab by dragging it onto New tab, not a bookmark ([#183](https://github.com/Wysnard/lointain/issues/183)) ([238f7f1](https://github.com/Wysnard/lointain/commit/238f7f1fe2442f5830ffe48e01cf2bb42e195b05))
* **agent:** the card's field sends or stops, and tabs stay in the sidebar ([#179](https://github.com/Wysnard/lointain/issues/179)) ([db80ccc](https://github.com/Wysnard/lointain/commit/db80cccc7ff018b6e778086c957b88660a9dfe31))
* **sidebar:** horizontal list for the Space dots and extensions dock ([#175](https://github.com/Wysnard/lointain/issues/175)) ([5a21c43](https://github.com/Wysnard/lointain/commit/5a21c431eca2aa3c1685cda49d1f1b16d0bc8358))
* **agent:** the agent's card stays open beside the page, and the pill can be dragged anywhere ([#174](https://github.com/Wysnard/lointain/issues/174)) ([f289fd4](https://github.com/Wysnard/lointain/commit/f289fd43d0630bd8363db66da83da319b8f87b0f))


### Bug Fixes

* **welcome:** the last step shows Lointain as the default browser once you confirm in macOS ([#176](https://github.com/Wysnard/lointain/issues/176)) ([5705dc8](https://github.com/Wysnard/lointain/commit/5705dc865ada7f3090d4b827ffa242a29187237a))

## [0.6.0](https://github.com/Wysnard/lointain/compare/v0.5.0...v0.6.0) (2026-12-26)


### Features

* **window:** keep the three window buttons on screen in full screen ([#166](https://github.com/Wysnard/lointain/issues/166)) ([0165806](https://github.com/Wysnard/lointain/commit/01658064f000dd50c91b01f4f5f922f6984951b9))

## [0.5.0](https://github.com/Wysnard/lointain/compare/v0.4.0...v0.5.0) (2026-12-26)


### Features

* **agent:** follow and answer every agent on its pill, with clearer folders ([#161](https://github.com/Wysnard/lointain/issues/161)) ([1878038](https://github.com/Wysnard/lointain/commit/18780387d3963da1b946e6f27d04593154d1dabd))
* **ui:** tabs move in turn, the agent's pill grows into its card, and menus open at once ([#162](https://github.com/Wysnard/lointain/issues/162)) ([fef58b0](https://github.com/Wysnard/lointain/commit/fef58b0ac5774f268ab2096994c898066354376e))

## [0.4.0](https://github.com/Wysnard/lointain/compare/v0.3.0...v0.4.0) (2026-12-25)


### Features

* **agent:** follow up directly on answers and collapse to pill ([#158](https://github.com/Wysnard/lointain/issues/158)) ([8531ef8](https://github.com/Wysnard/lointain/commit/8531ef8bdccefa29e5189a94232e9c328f6eb627))

## [0.3.0](https://github.com/Wysnard/lointain/compare/v0.2.2...v0.3.0) (2026-12-25)


### Changes

* The agent's pill replaces the Agent tab ([#149](https://github.com/Wysnard/lointain/issues/149)) ([3cdaa6e](https://github.com/Wysnard/lointain/commit/3cdaa6e181b7e5ba5ed6d28ee55c9345f0715004))
* README: a short page for someone deciding to try Lointain ([#148](https://github.com/Wysnard/lointain/issues/148)) ([0e4bab1](https://github.com/Wysnard/lointain/commit/0e4bab1abbdc4b2c75167c815c5ee04447ae6fb7))
* Let the private Space go like any other: ⇧⌘W and right-click menus ([#145](https://github.com/Wysnard/lointain/issues/145)) ([06f7e71](https://github.com/Wysnard/lointain/commit/06f7e710b80e20934db23775924197ee081085af))
* Show what Return and ⌘1–9 do while ⌘ or ⌥ is held ([#144](https://github.com/Wysnard/lointain/issues/144)) ([4a9b9e0](https://github.com/Wysnard/lointain/commit/4a9b9e0a1b83737ecb3b1c90678fc511b00e4c22))
* Show search engine icons in Settings and the command bar ([#143](https://github.com/Wysnard/lointain/issues/143)) ([a0b7dd6](https://github.com/Wysnard/lointain/commit/a0b7dd6ebf1a8003d361965d083751a887d4e082))
* Agent tab for Ask your agent, with provider icons instead of names ([#142](https://github.com/Wysnard/lointain/issues/142)) ([b88b8a7](https://github.com/Wysnard/lointain/commit/b88b8a739cb1866424cfc2d68470fdd9b56a4657))
* Run the pull request tests on Linux, not on GitHub's Macs ([#141](https://github.com/Wysnard/lointain/issues/141)) ([5334926](https://github.com/Wysnard/lointain/commit/53349264c8e93ceab1f7cf4da2a50d9d1dcbad16))
* Retire Stitch: the code, its docs and the board are the design's source ([#138](https://github.com/Wysnard/lointain/issues/138)) ([f0dce4e](https://github.com/Wysnard/lointain/commit/f0dce4e03c58d0296074bcdf2ed0189f65b75e87))
* The welcome, site permissions and the last text buttons use the library ([#139](https://github.com/Wysnard/lointain/issues/139)) ([934f672](https://github.com/Wysnard/lointain/commit/934f672dadfac8efd55743cf41bf9df696f36b86))
* The rest of the component library, and docs for all of it ([#137](https://github.com/Wysnard/lointain/issues/137)) ([27196cd](https://github.com/Wysnard/lointain/commit/27196cd28ba7ab697f83ab0a8eb78eb36854e4f0))
* One shared text field and one dropdown, with their docs ([#136](https://github.com/Wysnard/lointain/issues/136)) ([67ea3db](https://github.com/Wysnard/lointain/commit/67ea3db7760c026aee9b2078332c0f538ecdb6da))
* Component docs: clearer pages, and Strength becomes Variant ([#135](https://github.com/Wysnard/lointain/issues/135)) ([a6393d7](https://github.com/Wysnard/lointain/commit/a6393d783d987520a0ffaebeb23abc74d2e5e802))
* Component docs: pages for Switch and Segmented control, published on merge ([#134](https://github.com/Wysnard/lointain/issues/134)) ([b62a5a9](https://github.com/Wysnard/lointain/commit/b62a5a92492c7595aadbe844f683a32d54e504d9))
* Component docs in Rune: a live page for Button and Icon button ([#132](https://github.com/Wysnard/lointain/issues/132)) ([f87c6c0](https://github.com/Wysnard/lointain/commit/f87c6c0c2763803fc7e685040c585a6ceffa0bfa))
* One shared icon button, in two sizes ([#131](https://github.com/Wysnard/lointain/issues/131)) ([76386a1](https://github.com/Wysnard/lointain/commit/76386a14b830190e2ee4e2483b3fb316f0ca8246))
* One shared Button, and a playground of components grouped by what they are ([#130](https://github.com/Wysnard/lointain/issues/130)) ([9200cec](https://github.com/Wysnard/lointain/commit/9200cec79f663339ca0a4479132b1b7212d7e7a0))
* Say in the welcome and on the site that the agent can send what it reads to other sites ([#128](https://github.com/Wysnard/lointain/issues/128)) ([65b3692](https://github.com/Wysnard/lointain/commit/65b3692737fa9c20b1a26f80ec6b89aff33887ba))
* Ask your agent: ⌥↵ hands a task to your Claude Code ([#127](https://github.com/Wysnard/lointain/issues/127)) ([d655a38](https://github.com/Wysnard/lointain/commit/d655a38a63480d1ee2aa37eb28e827d6d68678fc))
* Trial: lointain mcp and an agent trial with the person's own agent ([#126](https://github.com/Wysnard/lointain/issues/126)) ([99b4e68](https://github.com/Wysnard/lointain/commit/99b4e6882de0bc18a957a61743bd1bdbe74a69f5))
* Refresh the property ledger and fix the awake-tab limit's unanswered question ([#124](https://github.com/Wysnard/lointain/issues/124)) ([6bec37b](https://github.com/Wysnard/lointain/commit/6bec37b1a2644f9c9f2171db6094b4b2a225a95a))
* Keep agent answers apart from Keep and Let go in the sidebar keys ([#123](https://github.com/Wysnard/lointain/issues/123)) ([8503d44](https://github.com/Wysnard/lointain/commit/8503d44e63444ee2ab993dbe799abe6ea0f5c36c))
* Rank the command bar by recency, any-order words and learned picks ([#121](https://github.com/Wysnard/lointain/issues/121)) ([d12a8e9](https://github.com/Wysnard/lointain/commit/d12a8e9bbcc3e8b57b71ea77477f17bab5f96df0))
* Agent rows: runs show their step, ask one question, and hand back a result ([#122](https://github.com/Wysnard/lointain/issues/122)) ([45a5fad](https://github.com/Wysnard/lointain/commit/45a5fade27eba6c3f79ba0f46d0e22c23020c1e2))
* Add sidebar keys (⌥⌘S), numbered bar rows (⌘1–⌘9), and a contextual empty bar ([#120](https://github.com/Wysnard/lointain/issues/120)) ([7229f63](https://github.com/Wysnard/lointain/commit/7229f633575ef37a3e4a1728d21271712d74830d))
* Keep history for a chosen time, and expire old visits (step 3 of SQLite history) ([#119](https://github.com/Wysnard/lointain/issues/119)) ([f349acd](https://github.com/Wysnard/lointain/commit/f349acd10e711f1ad8161d5da653fb389f23a18b))
* Show history by visit, and clear it by visit (step 2 of SQLite history) ([#118](https://github.com/Wysnard/lointain/issues/118)) ([aa14833](https://github.com/Wysnard/lointain/commit/aa14833a811769e2bc3cdee7bfce498fa41d9f81))
* Add ⌘D, ⌃D and ⌃W for keeping and letting go, page first ([#117](https://github.com/Wysnard/lointain/issues/117)) ([dad10ee](https://github.com/Wysnard/lointain/commit/dad10ee24c80a7150decc477866f24a332d58977))
* Keep the crash screen until another page replaces the dead one ([#116](https://github.com/Wysnard/lointain/issues/116)) ([1e68554](https://github.com/Wysnard/lointain/commit/1e68554b9130d8be92d82ad1e31f63d88da4b03f))
* Merge Archive into Let go, add one shelf, keep typed text past Undo ([#113](https://github.com/Wysnard/lointain/issues/113)) ([963af9c](https://github.com/Wysnard/lointain/commit/963af9c0b4921e0f6ba1b1a5433465e46115f0d7))
* Store browsing visits in history.db (SQLite) ([#115](https://github.com/Wysnard/lointain/issues/115)) ([044082f](https://github.com/Wysnard/lointain/commit/044082f6494ebdec09ad9017d613dd62f7efb9a1))
* Keep background live checks' windows under the desktop picture ([#114](https://github.com/Wysnard/lointain/issues/114)) ([c2b5f83](https://github.com/Wysnard/lointain/commit/c2b5f83129274901775069a8c9ec5c6e660428e5))
* Move audit-named UI flow tests into feature modules and remove the overlaps ([#110](https://github.com/Wysnard/lointain/issues/110)) ([71fcf3b](https://github.com/Wysnard/lointain/commit/71fcf3b98b27c2ef813c737203af60b8d5ad59f7))
* Upgrade Rune to 0b316f3, CEF to 158.1.1 and CI actions ([#107](https://github.com/Wysnard/lointain/issues/107)) ([e9ab29f](https://github.com/Wysnard/lointain/commit/e9ab29fa1853db44a6e30bc6248e46a514035288))
* Keep live extension icons in the dock when disk prefs reset ([#105](https://github.com/Wysnard/lointain/issues/105)) ([e754771](https://github.com/Wysnard/lointain/commit/e754771fb2238138ea57b633865722a8a9256ef8))
* Move Space archive and delete into confirmation dialogs ([#104](https://github.com/Wysnard/lointain/issues/104)) ([29cb5f6](https://github.com/Wysnard/lointain/commit/29cb5f6b4a1562fc94bf156c3789a9eca4ba3e01))
* Add Show all Spaces picker when the Spaces footer overflows ([a3da97b](https://github.com/Wysnard/lointain/commit/a3da97bb5ae153927cfb03dd3c6d5c64761a1f4c))
* Stop hover cursor flicker over page links ([#98](https://github.com/Wysnard/lointain/issues/98)) ([91ff84b](https://github.com/Wysnard/lointain/commit/91ff84bf701208471a6bddb064213f3327fa6872))
* Add 23 adversarial UI break scenarios and fix queued-move, mod, and site_scripts bugs ([#96](https://github.com/Wysnard/lointain/issues/96)) ([2cbcc4b](https://github.com/Wysnard/lointain/commit/2cbcc4b166ae417ed94e671d34c3c4552dc4c6f0))


### Bug Fixes

* Fix imports deleting history, and clear Chromium's own copy too ([#112](https://github.com/Wysnard/lointain/issues/112)) ([da26cd9](https://github.com/Wysnard/lointain/commit/da26cd9e41101ae765aa3caccdb4b1fdbb48e7d3))
* Fix three UX losses: closed-tab text, sidebar scroll, dead AI settings ([#108](https://github.com/Wysnard/lointain/issues/108)) ([5d70a80](https://github.com/Wysnard/lointain/commit/5d70a801b24e9b955d272c08ead1ca5f2d60dbab))
* Fix instant page redraw when moving fullscreen Lointain between monitors ([#103](https://github.com/Wysnard/lointain/issues/103)) ([0b10188](https://github.com/Wysnard/lointain/commit/0b101880564fb8708e7185f2f113cb98853cd04f))
* Fix Mac hook panics by containing them and using typed objc2 calls ([#101](https://github.com/Wysnard/lointain/issues/101)) ([11a868d](https://github.com/Wysnard/lointain/commit/11a868df8279611d537b2fa823c5994438826ff5))
* Fix fullscreen notes sent to a freed window delegate ([#102](https://github.com/Wysnard/lointain/issues/102)) ([cb85049](https://github.com/Wysnard/lointain/commit/cb85049aa924cb1ec5ed8bcb17cac84fa58db6f8))
* Fix RefCell re-entrancy panics in macOS parent and page cursor state ([#100](https://github.com/Wysnard/lointain/issues/100)) ([8469b80](https://github.com/Wysnard/lointain/commit/8469b80b0fd4a2817c41690c139282aa0dbea588))
* Fix shader layer hooks panic by prewarming affine effects ([#99](https://github.com/Wysnard/lointain/issues/99)) ([addafda](https://github.com/Wysnard/lointain/commit/addafda0b13110ff1f02f4cce77e93642cce3211))
* Fix Leave-site crash and closed-tab leaks found by live break hunt ([#97](https://github.com/Wysnard/lointain/issues/97)) ([9e0448c](https://github.com/Wysnard/lointain/commit/9e0448cab6eb1389de88077f8b4507cc8178a64b))

## [0.2.2](https://github.com/Wysnard/lointain/compare/v0.2.1...v0.2.2) (2026-12-19)


### Bug Fixes

* **macos:** forward scroll events outside command bar card to Chromium ([#93](https://github.com/Wysnard/lointain/issues/93)) ([fd84489](https://github.com/Wysnard/lointain/commit/fd844892689b244633e25784bf2944d2aa4562fa))

## [0.2.1](https://github.com/Wysnard/lointain/compare/v0.2.0...v0.2.1) (2026-12-19)


### Bug Fixes

* **macos:** keep Lointain fullscreen and traffic lights intact on video Escape ([#91](https://github.com/Wysnard/lointain/issues/91)) ([e9e56f8](https://github.com/Wysnard/lointain/commit/e9e56f830b18bdac6402f8c7f1423e6362329d91))


### Performance Improvements

* reduce Lointain RAM footprint with safe tab sleeping ([#89](https://github.com/Wysnard/lointain/issues/89)) ([156aa29](https://github.com/Wysnard/lointain/commit/156aa2906f0b4d25deede38c0556667d1111a681))

## [0.2.0](https://github.com/Wysnard/lointain/compare/v0.1.0...v0.2.0) (2026-12-18)


### Features

* **bar:** group results by kind and quiet the command bar ([#27](https://github.com/Wysnard/lointain/issues/27)) ([9a4fe75](https://github.com/Wysnard/lointain/commit/9a4fe756cfb3c3e66615d4de922fe76caef2b5b7))
* **cli:** add lointain CLI for live control and headless browsing ([#22](https://github.com/Wysnard/lointain/issues/22)) ([3b8f570](https://github.com/Wysnard/lointain/commit/3b8f570f11c07e4c154e669dc3b00c64361cd126))
* **design:** generate the Stitch components design system from code ([#37](https://github.com/Wysnard/lointain/issues/37)) ([a07cf58](https://github.com/Wysnard/lointain/commit/a07cf5816191b71d542d9445e81f3fcbdd899e88))
* **extensions:** list Chromium profile extensions and reload live ([f889706](https://github.com/Wysnard/lointain/commit/f8897060e6cdafd42847891fe491bdd266dd58f9))
* **extensions:** move pinned extensions into a scrolling dock ([#41](https://github.com/Wysnard/lointain/issues/41)) ([5d2158f](https://github.com/Wysnard/lointain/commit/5d2158fc0c7cf06e03ca648e122f80602fc2eb68))
* **extensions:** open popups beside their sidebar tile ([#40](https://github.com/Wysnard/lointain/issues/40)) ([8b2b422](https://github.com/Wysnard/lointain/commit/8b2b422f4df81781e84a51ebda1d23f57c4f3834))
* **extensions:** pinned extension tiles, ext command bar entries, and tab-first opening ([#32](https://github.com/Wysnard/lointain/issues/32)) ([b386812](https://github.com/Wysnard/lointain/commit/b386812522ceb2d4027b8f73b5f7e103538c4c14))
* **icon:** redraw app icon as Beacon command bar ([#26](https://github.com/Wysnard/lointain/issues/26)) ([67799d3](https://github.com/Wysnard/lointain/commit/67799d34b9a477785d26f8fba94ea5869e43a8ea))
* **pdf:** preview web, local, and downloaded PDFs in Lointain tabs ([#25](https://github.com/Wysnard/lointain/issues/25)) ([2f22a29](https://github.com/Wysnard/lointain/commit/2f22a2907a382084e348ae4733c2999a70b16065))
* **settings:** add native Settings tab with live appearance, shortcuts, and config editing ([#21](https://github.com/Wysnard/lointain/issues/21)) ([0a7e3ad](https://github.com/Wysnard/lointain/commit/0a7e3ad7cffdca6eeeb7cee60d25ef4f169205f8))
* **settings:** full parity for config keys and shortcuts across Settings, command bar, and CLI ([#30](https://github.com/Wysnard/lointain/issues/30)) ([8b2d08d](https://github.com/Wysnard/lointain/commit/8b2d08d0e02c1f97ee65d93ac3eec627526b9068))
* **toast:** add bottom-center action-feedback toast notifications ([#28](https://github.com/Wysnard/lointain/issues/28)) ([3a08e54](https://github.com/Wysnard/lointain/commit/3a08e54528e324b8c4322d5df7c02deaf8b3817f))
* **toast:** tint action toasts with the active space ([#36](https://github.com/Wysnard/lointain/issues/36)) ([86d2513](https://github.com/Wysnard/lointain/commit/86d251353cd2d2a93dd30d0a33db013baac9c6a6))
* **ui:** Air Refined redesign with sleeping tabs, history, and sidebar peek ([#35](https://github.com/Wysnard/lointain/issues/35)) ([9e02aa2](https://github.com/Wysnard/lointain/commit/9e02aa29e528fb0e4e24542a1387dffdffa0a5a3))
* **ui:** minimalist icon-first browser, search and command bar ([#24](https://github.com/Wysnard/lointain/issues/24)) ([7cd9414](https://github.com/Wysnard/lointain/commit/7cd941401e7d759e4d9c915a4192cf7ccd3e9367))
* **welcome:** add first-run welcome for import, AI and default browser ([#23](https://github.com/Wysnard/lointain/issues/23)) ([577b411](https://github.com/Wysnard/lointain/commit/577b411c34f23d4ca2b0c5be6869d5ffb79fb28a))


### Bug Fixes

* **bar:** open Settings Shortcuts for keyboard shortcuts command ([#29](https://github.com/Wysnard/lointain/issues/29)) ([3f6ed93](https://github.com/Wysnard/lointain/commit/3f6ed9369a1d531fc544fa80538038c6b65aadf1))
* **drag:** tab drag slots, pin pairs, split drops, and cancel cleanup ([#20](https://github.com/Wysnard/lointain/issues/20)) ([89b10f1](https://github.com/Wysnard/lointain/commit/89b10f18a1256b0a8e2b35648a9b02b3ba750cc1))
* **pages:** follow the Mac's light or dark mode by default ([#38](https://github.com/Wysnard/lointain/issues/38)) ([730095b](https://github.com/Wysnard/lointain/commit/730095b982359358174be2902a30409b654fe27e))


### Performance Improvements

* 3x faster sidebar redraw and 2.8x faster command-bar ranking ([#42](https://github.com/Wysnard/lointain/issues/42)) ([aa798f1](https://github.com/Wysnard/lointain/commit/aa798f1182121ea4a88d7dd09ca377ee5f268bc5))

## Changelog

## Unreleased

- Each Space has its own logins: its own cookies, site storage, saved passwords, autofill and site permissions (see README, "Each Space has its own logins"). Upgrading keeps you signed in in every Space.
- `lointain spaces delete <name|id>` and `lointain spaces reset <name|id>` both need `--yes`, as each deletes logins (reset signs a Space out of every site). Without it, the command says what would go and prints the exact command to run.
- `lointain spaces jars` lists each Space's cookie jar, and any jar kept on disk that no Space uses now; `lointain spaces jars forget <jar> --yes` forgets one (also in Settings → General → Logins per Space, and the bar's "Forget unused logins…").
- Sleeping tabs: a tab holding a form field with text in it no longer sleeps, so that text is not lost.
