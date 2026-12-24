# Private remote access from an iPhone or iPad

For setup without Terminal, use **Archive setup → Private access** in Anamnesis. [Mac mini setup guide](MAC-MINI-SETUP.md)

Use Safari to ask the SSD archive questions while Anamnesis runs on your Mac mini. Answers link to excerpts labeled with their PDF page, imported chat message or saved memory version. The Mac runs search, OCR and local Ollama inference. The mobile page supports archive chat and citation excerpts. Archive editing, file downloads and MCP setup are handled separately.

## Set up the Mac mini

1. Install an Anamnesis build containing remote access in **Applications**. Sign in to the Mac account that will own the archive. Mount and unlock the encrypted SSD, then select it in Anamnesis and run an SSD archive question locally.
2. Run Ollama on the Mac with its default local listener at `127.0.0.1:11434`. Use `ollama list` to check the model name. For a 16 GB Mac mini, start with `qwen3:4b-instruct` (`ollama pull qwen3:4b-instruct`). If you want semantic search, also install `nomic-embed-text:v1.5` and add `--semantic` to the Anamnesis command below. The Ollama macOS app can open at login through **System Settings → General → Login Items & Extensions**. [Apple login item instructions](https://support.apple.com/guide/mac-help/open-items-automatically-when-you-log-in-mh15189/mac)
3. Install and connect Tailscale on the Mac, [iPhone and iPad](https://tailscale.com/docs/install/ios). Use the same Tailscale account on all three. Find the Mac mini’s full DNS name in **Machines** in the Tailscale admin console and the exact account login under **Users**. Enable MagicDNS and HTTPS certificates as prompted when setting up Serve. [Tailscale for macOS](https://tailscale.com/docs/install/mac), [Tailscale Serve prerequisites](https://tailscale.com/docs/features/tailscale-serve)
4. Open Terminal on the Mac mini. Replace the example hostname and login below. The first command registers a per-user background service that starts at login and keeps running when you quit the Anamnesis window.

   ```sh
   anamnesis="/Applications/Anamnesis.app/Contents/MacOS/anamnesis"
   "$anamnesis" --remote-enable "mac-mini.example.ts.net" "you@example.com" "qwen3:4b-instruct"
   ```

5. Check that port 7443 is free in `tailscale serve status`, then start the private HTTPS route. If your Tailscale installation has no `tailscale` command, use `/Applications/Tailscale.app/Contents/MacOS/Tailscale` in its place. [Tailscale macOS CLI](https://tailscale.com/docs/reference/tailscale-cli?tab=macos), [Tailscale Serve CLI](https://tailscale.com/docs/reference/tailscale-cli/serve)

   ```sh
   tailscale serve status
   tailscale serve --bg --https=7443 http://127.0.0.1:17741
   ```

6. On your iPhone or iPad, connect Tailscale and open the printed HTTPS URL in Safari. Try a question whose source you can verify. Quit the Mac’s Anamnesis window and try again. Disconnect Tailscale on the mobile device with Wi-Fi off and confirm the page is unreachable. Reconnect before using Anamnesis again.

## Daily use and recovery

- Leave the Mac awake, connected and logged in, with the SSD mounted. Locking the screen is fine. After a reboot, sign in and unlock the SSD when prompted. Anamnesis and the Tailscale Serve route resume in the background. [Apple’s sleep and wake settings](https://support.apple.com/guide/mac-help/set-sleep-and-wake-settings-mchle41a6ccd/mac), [Tailscale Serve restart behaviour](https://tailscale.com/docs/reference/tailscale-cli/serve#effects-of-rebooting-and-restarting)
- If the browser shows a forbidden message, verify the full HTTPS URL including `:7443`, and confirm the mobile device is logged into the authorized Tailscale account. The remote page has no Anamnesis password or Keychain prompt.
- If the route cannot connect, check the background job with `launchctl print "gui/$(id -u)/com.jxmesmaherry.hermesllm.remote"` and review the HTTPS route with `tailscale serve status`. If a question reports an unavailable archive, check the SSD mount, unlock state and macOS removable-volume access from the archive account. If the page reports a model error, check that Ollama is running and the configured model appears in `ollama list`.
- To switch archives, models or the approved login, rerun the Anamnesis enable command. It pins the archive selected in the desktop app at the time of setup. On a replacement Mac, open the existing SSD archive in Anamnesis and repeat setup using the replacement Mac’s Tailscale name. The background service and Tailscale route are configured per Mac.
- To turn off access, run both commands on the Mac. The archive stays on the SSD.

  ```sh
  tailscale serve --bg --https=7443 off
  "/Applications/Anamnesis.app/Contents/MacOS/anamnesis" --remote-disable
  ```

## Access boundaries

Anamnesis binds only to loopback. Tailscale Serve terminates HTTPS and asserts the connecting account. Anamnesis checks that identity for every request and rejects Funnel requests. Port 7443 is outside the ports supported by Funnel. Keep the route dedicated to local Anamnesis and use a trusted Mac account and trusted mobile devices. The service trusts the Mac’s local software because it can reach the loopback listener. [Tailscale identity headers](https://tailscale.com/docs/features/tailscale-serve#identity-headers), [Funnel port limits](https://tailscale.com/docs/features/tailscale-funnel#requirements-and-limitations)

Questions, generated answers and excerpts are transmitted to the authorized browser. The remote page requests no caching and keeps the current answer in the page instead of saving remote chat history. Use device passcodes, and revoke a lost device in Tailscale. Public HTTPS certificate records may include the Mac’s DNS name, so choose a hostname that contains no client or matter names. [Tailscale HTTPS certificates](https://tailscale.com/docs/how-to/set-up-https-certificates)
