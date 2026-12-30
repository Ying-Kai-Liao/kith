import { execFile } from 'node:child_process'
import { EventEmitter } from 'node:events'
import { existsSync, rmSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { app, BrowserWindow, ipcMain, Notification, powerMonitor, shell } from 'electron'
import electronUpdater, { type UpdateInfo } from 'electron-updater'
import type { UpdateState } from '../shared/ipc'
import { UPDATE_FEED } from '../shared/update-feed'
import { identity } from './environment'
import { prefs, type HostController } from './host-controller'

const { autoUpdater } = electronUpdater

/**
 * The app's own updates (electron-updater, GitHub releases; packaged `main` builds only, so a
 * local `dev` build never replaces itself with a release). Off until Kith publishes its own
 * feed (`UPDATE_FEED`): the builds carry no feed, and a staged download is discarded at launch. Kith
 * coordinates its background services before the installer replaces the app: the host is
 * stopped first, and a restart marker makes the next launch reinstall it from the new bundle.
 * An update the person didn't ask for is announced once per version in a system notification, since
 * the badge and the tray go unseen while no window is open or Kith is behind other apps.
 */
const enabled = app.isPackaged && UPDATE_FEED !== null

export class Updates extends EventEmitter {
  state: UpdateState = {
    supported: enabled,
    checking: false,
    availableVersion: null,
    downloadPercent: null,
    staged: false,
    installing: false,
    autoCheck: prefs.get('updatesAutoCheck') !== false,
    // On unless turned off: installs still wait until Kith is idle.
    autoDownload: prefs.get('updatesAutoDownload') !== false,
    lastCheck: (prefs.get('updatesLastCheck') as number | undefined) ?? null,
    error: null,
    waitingForApp: null,
  }
  private userInitiated = false
  /** The person chose Update: restart into the release as soon as it's downloaded. */
  private installWhenDownloaded = false
  private preparing: Promise<boolean> | null = null
  private prepared = false
  private updateGeneration = 0
  private openApp: () => void = () => {}
  /** Held so its handlers are not garbage collected while it shows. */
  private notification: Notification | null = null

  constructor(private host: HostController) {
    super()
  }

  register(windows: () => BrowserWindow[], openApp: () => void) {
    this.openApp = openApp
    ipcMain.handle('updates:state', () => this.state)
    ipcMain.on('updates:check', () => this.check())
    ipcMain.on('updates:install', () => this.installNow())
    ipcMain.on('updates:autoCheck', (_e, on: boolean) => this.setAutoCheck(on))
    ipcMain.on('updates:autoDownload', (_e, on: boolean) => this.setAutoDownload(on))
    this.on('setAutoCheck', (on: boolean) => this.setAutoCheck(on))
    this.on('setAutoDownload', (on: boolean) => this.setAutoDownload(on))
    this.on('change', () => {
      for (const w of windows()) w.webContents.send('updates:change', this.state)
    })
    if (!enabled) {
      if (app.isPackaged) discardStagedUpdate()
      else removeStuckShipIt()
      return
    }
    removeStuckShipIt()
    // macOS relaunches the updated app from the background, behind the app in front, and ignores
    // `app.focus` there (cooperative activation); opening its own bundle brings it forward.
    if (prefs.get('updateRelaunchInFront') === true) {
      prefs.set('updateRelaunchInFront', false)
      if (process.platform === 'darwin') void shell.openPath(join(app.getPath('exe'), '../../..'))
    }

    autoUpdater.autoDownload = false
    autoUpdater.autoInstallOnAppQuit = true
    autoUpdater.on('checking-for-update', () => this.set({ checking: true, error: null }))
    autoUpdater.on('update-not-available', () => this.upToDate())
    autoUpdater.on('update-available', (info) => this.available(info))
    autoUpdater.on('download-progress', ({ percent }) => {
      const rounded = Math.floor(percent)
      if (this.state.downloadPercent !== null && rounded !== this.state.downloadPercent) this.set({ downloadPercent: rounded })
    })
    // Ready to install: the person restarts from the Updates page or the notification, or it installs once idle.
    // Having chosen Update already, they get the restart now and no notification.
    autoUpdater.on('update-downloaded', (info) => {
      this.set({ staged: true, downloadPercent: null, availableVersion: info.version })
      if (!this.installWhenDownloaded) {
        this.installWhenIdle()
        return this.notify(info.version, `Kith ${info.version} is ready`, 'Restart Kith to finish updating.', 'Restart')
      }
      this.installWhenDownloaded = false
      void this.install(true)
    })
    // The latest release has no update feed for this platform until its build finishes
    // uploading: nothing to offer yet.
    autoUpdater.on('error', (error: Error & { code?: string }) =>
      error.code === 'ERR_UPDATER_CHANNEL_FILE_NOT_FOUND' ? this.upToDate() : this.failed(error))

    // A staged update installs on Quit, once the host has actually stopped.
    app.on('before-quit', (event) => {
      if (!this.state.staged || this.prepared) return
      event.preventDefault()
      void this.prepare().then((ready) => ready && app.quit())
    })

    setTimeout(() => this.scheduled(), 30_000)
    setInterval(() => {
      removeStuckShipIt()
      this.scheduled()
    }, 3600_000)
  }

  setAutoCheck(on: boolean) {
    prefs.set('updatesAutoCheck', on)
    this.set({ autoCheck: on })
  }

  setAutoDownload(on: boolean) {
    prefs.set('updatesAutoDownload', on)
    this.set({ autoDownload: on })
  }

  private set(change: Partial<UpdateState>) {
    this.state = { ...this.state, ...change }
    this.emit('change')
  }

  private checked(change: Partial<UpdateState>) {
    const now = Date.now()
    prefs.set('updatesLastCheck', now)
    this.set({ checking: false, lastCheck: now, ...change })
  }

  private upToDate() {
    this.installWhenDownloaded = false
    this.userInitiated = false
    this.checked({ availableVersion: null })
  }

  private failed(error: unknown) {
    this.updateGeneration++
    this.installWhenDownloaded = false
    prefs.set('updateRelaunchInFront', false)
    // A preparation still stopping the host restores it after stop completes.
    if (this.prepared) {
      this.prepared = false
      this.host.resumeAfterCancelledUpdate()
    }
    const message = error instanceof Error ? error.message : String(error)
    this.checked({ downloadPercent: null, installing: false, error: this.userInitiated || this.state.staged ? message : null })
    this.userInitiated = false
  }

  /** Daily. */
  private scheduled() {
    if (!this.state.autoCheck || this.state.checking || this.state.staged) return
    const interval = 24 * 3600_000
    if (this.state.lastCheck && Date.now() - this.state.lastCheck < interval - 60_000) return
    this.userInitiated = false
    void autoUpdater.checkForUpdates().catch(() => {})
  }

  /** Checks, downloads, or once a release is staged, restarts into it. */
  check() {
    if (!enabled) return
    if (this.state.staged) return void this.install(true)
    if (this.state.downloadPercent !== null) return
    this.userInitiated = true
    this.set({ error: null })
    void autoUpdater.checkForUpdates().catch(() => {})
  }

  /** The sidebar's Update badge: restarts into the available release, downloading it first. */
  installNow() {
    if (!enabled || !this.state.availableVersion) return
    if (this.state.staged) return void this.install(true)
    this.installWhenDownloaded = true
    this.check()
  }

  private available(info: UpdateInfo) {
    this.checked({ availableVersion: info.version, waitingForApp: null })
    if (this.userInitiated || this.state.autoDownload) {
      this.set({ downloadPercent: 0 })
      void autoUpdater.downloadUpdate().catch(() => {})
    } else {
      this.notify(info.version, `Kith ${info.version} is available`, 'Kith restarts to install it.', 'Update')
    }
  }

  /**
   * Silent for a check or update the person started, and after the first time for a version (remembered across
   * launches: the daily check finds the same release again, and each launch stages a cached download again).
   * Only the button installs; a click on the body brings the app forward.
   */
  private notify(version: string, title: string, body: string, button: string) {
    if (this.userInitiated || this.installWhenDownloaded || this.state.installing) return
    if (prefs.get('updatesNotifiedVersion') === version) return
    // A notification that can't be shown must not break the update itself.
    try {
      if (!Notification.isSupported()) return
      this.notification?.close()
      this.notification = new Notification({ title, body, actions: [{ type: 'button', text: button }] })
      this.notification.on('action', () => this.installNow())
      this.notification.on('click', () => this.openApp())
      this.notification.show()
      prefs.set('updatesNotifiedVersion', version)
    } catch (error) {
      console.error(`updates: couldn't show the notification: ${error instanceof Error ? error.message : String(error)}`)
    }
  }

  /** Waits until the app is in the background, nobody has typed for ten minutes and no bot is working. */
  private installWhenIdle() {
    const timer = setInterval(async () => {
      if (!this.state.staged) return clearInterval(timer)
      if (!this.state.autoDownload || BrowserWindow.getFocusedWindow() || powerMonitor.getSystemIdleTime() < 600) return
      if (!(await this.host.isIdleForUpdate())) return
      clearInterval(timer)
      void this.install(false)
    }, 30_000)
  }

  private prepare(): Promise<boolean> {
    if (this.prepared) return Promise.resolve(true)
    const generation = this.updateGeneration
    this.preparing ??= (async () => {
      try {
        await this.host.prepareForUpdate()
        if (generation !== this.updateGeneration) {
          this.host.resumeAfterCancelledUpdate()
          return false
        }
        this.prepared = true
        this.set({ error: null })
        return true
      } catch (error) {
        this.set({ error: `Update paused: ${error instanceof Error ? error.message : error}` })
        this.host.resumeAfterCancelledUpdate()
        return false
      } finally {
        this.preparing = null
      }
    })()
    return this.preparing
  }

  /** `inFront`: the person chose to restart, so the relaunched app comes forward. */
  private async install(inFront: boolean) {
    if (this.state.installing) return
    this.set({ installing: true })
    try {
      // It must not outlive the restart.
      this.notification?.close()
      this.notification = null
      if (!(await this.prepare())) return this.set({ installing: false })
      if (inFront) prefs.set('updateRelaunchInFront', true)
      autoUpdater.quitAndInstall(true, true)
    } catch (error) {
      this.failed(error)
    }
  }
}

/**
 * macOS's installer job (Squirrel's ShipIt) restarts every 2 s until it exits cleanly, so once its
 * update request is gone (a cleaned Caches folder) it fails forever and its log grows without
 * bound. An idle job without a request can't install anything: remove it.
 */
function removeStuckShipIt() {
  if (process.platform !== 'darwin') return
  const label = `${identity.appId}.ShipIt`
  if (existsSync(join(homedir(), 'Library/Caches', label, 'ShipItState.plist'))) return
  execFile('/bin/launchctl', ['list', label], (error, stdout) => {
    // Not submitted, or running right now (the next check finds it idle).
    if (error || stdout.includes('"PID" =')) return
    execFile('/bin/launchctl', ['remove', label], () => {})
  })
}

/**
 * Throws away a release the earlier updater staged (an app with no feed has none to apply): macOS's
 * installer job (ShipIt) would otherwise apply it when the app quits, and electron-updater
 * keeps the download in its cache.
 */
function discardStagedUpdate() {
  if (process.platform !== 'darwin') return
  const label = `${identity.appId}.ShipIt`
  const caches = join(homedir(), 'Library/Caches')
  execFile('/bin/launchctl', ['remove', label], () => {})
  // A leftover that can't be deleted must not stop the app from starting.
  try { rmSync(join(caches, label), { recursive: true, force: true }) } catch {}
}
