import { useEffect, useState } from "react";
import {
  Check,
  Database,
  Download,
  HardDrive,
  Network,
  ShieldCheck,
} from "lucide-react";
import { bridge, errorText } from "./bridge";
import { Button } from "./components";
import type { Controls } from "./Setup";
import type {
  ArchiveStatus,
  BackupSetupStatus,
  TailscaleSetupStatus,
} from "./types";

const steps = [
  { title: "Archive SSD", icon: HardDrive },
  { title: "Encrypted backups", icon: ShieldCheck },
  { title: "Local model", icon: Database },
  { title: "Private access", icon: Network },
];

const starterModel = "qwen3:4b-instruct";

export default function ArchiveSetup({
  config,
  health,
  models,
  busy,
  run,
  refresh,
  save,
  report,
  finish,
}: Controls & {
  report: (error: string) => void;
  finish: (ready: boolean) => Promise<void>;
}) {
  const [step, setStep] = useState(0);
  const [archive, setArchive] = useState<ArchiveStatus>();
  const [backup, setBackup] = useState<BackupSetupStatus | null>(null);
  const [keyNeeded, setKeyNeeded] = useState(false);
  const [keySaved, setKeySaved] = useState(false);
  const [tailscale, setTailscale] = useState<TailscaleSetupStatus>();
  const [remoteUrl, setRemoteUrl] = useState("");
  const [model, setModel] = useState(config.model);
  const [download, setDownload] = useState("");
  const ready = archive?.state === "ready";
  const ollama = health?.ollama.state === "running";
  const installed = models.filter(
    ({ name }) => !/(?:[:-]cloud$)|^ollama\.com\//i.test(name),
  );
  const localModel = ollama && installed.some(({ name }) => name === model);

  useEffect(() => {
    let active = true;
    void bridge
      .archiveStatus()
      .then((value) => {
        if (active) setArchive(value);
      })
      .catch((error) => {
        if (active) report(errorText(error));
      });
    return () => {
      active = false;
    };
  }, [report]);

  useEffect(() => {
    let active = true;
    if (step === 1) {
      void bridge
        .backupSetupStatus()
        .then((value) => {
          if (active) setBackup(value);
        })
        .catch((error) => {
          if (active) report(errorText(error));
        });
    }
    if (step === 3) {
      void bridge
        .tailscaleSetupStatus()
        .then((value) => {
          if (active) {
            setTailscale(value);
            setRemoteUrl(value.state === "connected" ? (value.url ?? "") : "");
          }
        })
        .catch((error) => {
          if (active) report(errorText(error));
        });
    }
    return () => {
      active = false;
    };
  }, [step, report]);

  function chooseArchive(create: boolean) {
    void run("Opening the archive…", async () => {
      const next = await bridge.chooseArchive(create);
      if (next) {
        setArchive(next);
        setBackup(null);
        setKeyNeeded(false);
        setKeySaved(false);
      }
    });
  }

  function prepareBackup(existing: boolean) {
    void run(
      "Preparing encrypted backups. The first snapshot can take a while…",
      async () => {
        const next = await bridge.setupBackup(existing);
        if (next) {
          setBackup(next);
          setKeyNeeded(!existing);
          setKeySaved(false);
        }
      },
    );
  }

  function checkTailscale() {
    void run("Checking the Tailscale connection…", async () => {
      const next = await bridge.tailscaleSetupStatus();
      setTailscale(next);
      setRemoteUrl(next.state === "connected" ? (next.url ?? "") : "");
    });
  }

  function open(target: string) {
    void run("Opening…", () => bridge.open(target));
  }

  function next() {
    if (step === 3) {
      void run("Finishing archive setup…", () => finish(ready));
    } else if (step === 2 && localModel && model !== config.model) {
      void run("Saving your local model…", async () => {
        await save({ ...config, model });
        setStep(3);
      });
    } else {
      setStep(step + 1);
    }
  }

  return (
    <div className="archive-setup">
      <header className="archive-setup-heading">
        <h1>Set up your Anamnesis archive</h1>
        <p>
          Connect your drives and choose how you’ll use Anamnesis from this Mac
          and your other devices.
        </p>
      </header>
      <div className="archive-wizard">
        <ol className="archive-wizard-steps" aria-label="Setup steps">
          {steps.map(({ title, icon: Icon }, index) => (
            <li key={title} aria-current={step === index ? "step" : undefined}>
              {index < step ? <Check size={18} /> : <Icon size={18} />}
              {title}
            </li>
          ))}
        </ol>
        <section
          className="panel archive-wizard-panel"
          aria-labelledby="archive-step-title"
        >
          <h2 id="archive-step-title">{steps[step].title}</h2>

          {step === 0 && (
            <>
              <p>
                Connect and unlock the external SSD you want to use. Choose a
                dedicated folder on an APFS (Encrypted) drive.
              </p>
              <div className="button-row">
                <Button disabled={!!busy} onClick={() => chooseArchive(true)}>
                  Create on SSD
                </Button>
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => chooseArchive(false)}
                >
                  Open existing archive
                </Button>
              </div>
              <div className="button-row">
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => {
                    void run(
                      "Restoring and verifying the latest complete snapshot…",
                      async () => {
                        const next = await bridge.restoreArchive();
                        if (next) setArchive(next);
                      },
                    );
                  }}
                >
                  Restore from backup
                </Button>
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => open("disk-utility")}
                >
                  Open Disk Utility
                </Button>
              </div>
              {archive?.state === "ready" && (
                <p className="success-note">
                  <Check size={18} /> Archive ready{" "}
                  <span className="archive-setup-path">
                    {archive.location.path}
                  </span>
                </p>
              )}
              {archive?.state === "unavailable" && (
                <p role="status">{archive.detail}</p>
              )}
            </>
          )}

          {step === 1 && (
            <>
              <p>
                Connect a second physical drive. Anamnesis makes an encrypted
                snapshot now and then every six hours while the Mac is logged in
                and both drives are available.
              </p>
              <div className="button-row">
                <Button disabled={!!busy} onClick={() => prepareBackup(false)}>
                  Choose backup drive
                </Button>
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => prepareBackup(true)}
                >
                  Use existing backup
                </Button>
              </div>
              {backup && (
                <>
                  <div className="archive-setup-status">
                    <strong>
                      {backup.scheduled
                        ? "Automatic backups are on"
                        : "Reconnect automatic backups to this app"}
                    </strong>
                    <span className="archive-setup-path">
                      {backup.repository}
                    </span>
                    {backup.last_success && (
                      <span>
                        Last snapshot{" "}
                        {new Date(backup.last_success * 1000).toLocaleString()}
                      </span>
                    )}
                    {backup.last_error && (
                      <span role="status">{backup.last_error}</span>
                    )}
                    {!backup.scheduled && (
                      <Button
                        disabled={!!busy}
                        onClick={() => {
                          void run(
                            "Reconnecting and taking a new snapshot…",
                            async () => {
                              setBackup(await bridge.resumeBackup());
                            },
                          );
                        }}
                      >
                        Resume automatic backups
                      </Button>
                    )}
                  </div>
                  <p>
                    Keep a recovery key copy somewhere you can reach
                    independently of this Mac and the backup drive.
                  </p>
                  <Button
                    secondary
                    disabled={!!busy}
                    onClick={() => {
                      void run(
                        "Saving a private recovery key copy…",
                        async () => {
                          if (await bridge.exportRecoveryKey()) {
                            setKeySaved(true);
                            setKeyNeeded(false);
                          }
                        },
                      );
                    }}
                  >
                    Save recovery key…
                  </Button>
                  {keySaved && (
                    <p className="success-note">
                      <Check size={18} /> Recovery key copy saved
                    </p>
                  )}
                </>
              )}
            </>
          )}

          {step === 2 && (
            <>
              <p>
                Ollama runs your archive model on the Mac. Qwen 3 4B is a
                starting point for a 16 GB Mac mini.
              </p>
              <div className="button-row">
                {!ollama && (
                  <Button
                    secondary
                    disabled={!!busy}
                    onClick={() =>
                      open(
                        health?.ollama.state === "missing"
                          ? "ollama-download"
                          : "ollama",
                      )
                    }
                  >
                    {health?.ollama.state === "missing"
                      ? "Download Ollama"
                      : "Open Ollama"}
                  </Button>
                )}
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => void run("Checking Ollama…", refresh)}
                >
                  Check Ollama
                </Button>
              </div>
              {installed.length > 0 && (
                <label className="archive-setup-model">
                  Archive model
                  <select
                    value={localModel ? model : ""}
                    disabled={!!busy}
                    onChange={(event) => setModel(event.target.value)}
                  >
                    {!localModel && (
                      <option value="">Choose an installed model</option>
                    )}
                    {installed.map(({ name }) => (
                      <option key={name} value={name}>
                        {name}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              {ollama &&
                !installed.some(({ name }) => name === starterModel) && (
                  <Button
                    disabled={!!busy}
                    onClick={() => {
                      setDownload("");
                      void run(
                        "Downloading the recommended local model…",
                        async () => {
                          try {
                            await bridge.pull(
                              starterModel,
                              ({ status, completed, total }) => {
                                setDownload(
                                  total && completed !== undefined
                                    ? `${Math.floor((completed * 100) / total)}%`
                                    : (status ?? ""),
                                );
                              },
                            );
                            await refresh();
                            setModel(starterModel);
                          } finally {
                            setDownload("");
                          }
                        },
                      );
                    }}
                  >
                    <Download size={16} /> Download Qwen 3 4B
                  </Button>
                )}
              {download && <p role="status">{download}</p>}
            </>
          )}

          {step === 3 && (
            <>
              <p>
                Use Tailscale on the Mac and sign in with the same account on
                your iPhone or iPad. Anamnesis will set up a private HTTPS link
                for that account.
              </p>
              <div className="button-row">
                {(!tailscale || tailscale.state === "missing") && (
                  <Button
                    secondary
                    disabled={!!busy}
                    onClick={() => open("tailscale-download")}
                  >
                    Download Tailscale
                  </Button>
                )}
                <Button
                  secondary
                  disabled={!!busy}
                  onClick={() => open("tailscale")}
                >
                  Open Tailscale
                </Button>
                <Button secondary disabled={!!busy} onClick={checkTailscale}>
                  Check connection
                </Button>
              </div>
              {tailscale?.state === "disconnected" && (
                <p role="status">
                  Connect Tailscale on this Mac, then check again.
                </p>
              )}
              {tailscale?.state === "connected" && (
                <>
                  <div className="archive-setup-status">
                    <strong>{tailscale.owner}</strong>
                    <span>{tailscale.hostname}</span>
                  </div>
                  {!tailscale.https_ready && (
                    <>
                      <p>
                        Enable MagicDNS and HTTPS Certificates in your Tailscale
                        DNS settings, then check the connection again.
                      </p>
                      <Button
                        secondary
                        disabled={!!busy}
                        onClick={() => open("tailscale-dns")}
                      >
                        Open Tailscale DNS settings
                      </Button>
                    </>
                  )}
                  {!localModel && (
                    <p>Use Back to choose an installed local model first.</p>
                  )}
                  {tailscale.https_ready && !remoteUrl && (
                    <Button
                      disabled={!!busy || !localModel}
                      onClick={() => {
                        void run("Starting private access…", async () => {
                          setRemoteUrl(
                            await bridge.enableTailscale(
                              model,
                              tailscale.owner,
                            ),
                          );
                        });
                      }}
                    >
                      Enable private access
                    </Button>
                  )}
                </>
              )}
              {remoteUrl && (
                <div className="archive-setup-status">
                  <strong>Private link ready</strong>
                  <code className="archive-setup-path">{remoteUrl}</code>
                  <span>
                    Open this address in Safari on a device connected to your
                    Tailscale account.
                  </span>
                  <Button
                    secondary
                    disabled={!!busy}
                    onClick={() =>
                      void run("Copying the private link…", () =>
                        navigator.clipboard.writeText(remoteUrl),
                      )
                    }
                  >
                    Copy link
                  </Button>
                </div>
              )}
            </>
          )}

          <footer className="archive-wizard-footer">
            <Button
              secondary
              disabled={!!busy}
              onClick={() => {
                if (step > 0) setStep(step - 1);
                else void run("Closing setup…", () => finish(ready));
              }}
            >
              {step ? "Back" : "Set up later"}
            </Button>
            <Button
              disabled={!!busy || !ready || (step === 1 && keyNeeded)}
              onClick={next}
            >
              {step === 3
                ? "Finish setup"
                : step === 1 && !backup?.scheduled
                  ? "Skip backups for now"
                  : step === 2 && !localModel
                    ? "Skip model for now"
                    : "Continue"}
            </Button>
          </footer>
        </section>
      </div>
    </div>
  );
}
