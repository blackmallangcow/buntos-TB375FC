# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## Software Update page (settings/src/pages/update.rs)

page-update = Software Update
page-update-keywords = update upgrade new version security patch kernel rollback restore

# Top card: current state
update-checking = Checking for updates…
update-available = Updates are available
update-needs-restart = Requires a restart after installing
update-now = Update Now
update-none = Your system is up to date
# While updates for apps and system components remain
update-none-buntos = buntOS is up to date
update-last-check = Last checked: { $when }
update-check = Check Now
update-check-again = Check Again
update-check-failed = Couldn’t check for updates
update-install-failed = Couldn’t install the updates
update-kernel-failed = Couldn’t install the kernel
update-parts-failed = Couldn’t update apps and system components
update-retry = Try Again
update-broken = Can’t update yet
update-broken-description = The packages in the repository don’t match each other, and updating now would remove buntOS. Check again in a few days.

# In progress
update-preparing = Preparing to install…
update-waiting = Waiting for another installation to finish…
update-authorizing = Waiting for administrator authentication…
update-downloading = Downloading…
update-installing = Installing…
update-kernel-downloading = Downloading the kernel…
update-kernel-installing = Installing the kernel…
update-parts-downloading = Downloading apps and system components…
update-parts-installing = Installing apps and system components…
update-progress-size = { $percent }% of { $size }
update-progress-percent = { $percent }%
update-keep-power = Don’t turn off the power until this finishes.

# What changes
# When only the package with this device’s files is missing
update-buntos-device = System files for this device
update-parts-title = Apps and System Components
update-parts-now = Update
update-parts-broken = The packages in the repository don’t match each other yet. Check again in a few days.
update-parts-count = { $count ->
    [one] 1 item
   *[other] { $count } items
}
update-parts-security = { $count ->
    [one] 1 item
   *[other] { $count } items
} · { $security ->
    [one] includes 1 security fix
   *[other] includes { $security } security fixes
}
update-details = Details…
update-details-security = Security
update-details-removals = To Be Removed
update-kernel-row = Kernel (Hardware Drivers)
update-kernel-change = #{ $from } → #{ $to }

# Asked only when there is a kernel or something is removed
update-kernel-title = This also changes the kernel
update-kernel-only-title = This changes the kernel
# $key is the key that opens the recovery screen, as told by the device
update-kernel-description =
    If the device doesn’t start after restarting, turn off the power, turn it on while holding the { $key ->
        [volume-up] volume up
       *[volume-down] volume down
    } key, and choose “이전 커널로 켜기” (start with the previous kernel).
update-without-kernel = Update Without Kernel
update-removals = { $count ->
    [one] Updating removes 1 item
   *[other] Updating removes { $count } items
}
update-confirm = Update

# Roll back
update-rollback-title = Roll Back to an Earlier State
update-rollback-description = Rolls back apps and the system. Your files stay as they are.
update-rollback-description-home = Rolls back apps, the system, and your files.
update-rollback = Roll Back…
update-rollback-question = Roll back to when?
# A point is described like “Before updating buntOS, kernel #395, 10 others”. $list joins update-change-* with
# update-clause-separator, updated names with update-list-separator, installed and removed names with update-and
update-point-before = Before { $list }
update-point-no-kernel = The kernel from that time is gone, so you can’t roll back to it.
update-change-updated = updating { $names }
update-change-installed = installing { $names }
update-change-removed = removing { $names }
update-kernel = kernel #{ $build }
update-parts = { $count ->
    [one] 1 app or system component
   *[other] { $count } apps and system components
}
update-others = { $count ->
    [one] 1 other
   *[other] { $count } others
}
update-apps = { $count ->
    [one] 1 app
   *[other] { $count } apps
}
update-list-separator = { ", " }
update-clause-separator = { "; " }
update-and = { " and " }
update-kernel-only = Kernel Only
update-rollback-note = Apps installed and system settings changed since then will be lost. Your files and accounts stay as they are.
update-rollback-note-home = Apps installed and system settings changed since then will be lost. Your files and accounts also go back to that time.
update-rollback-note-kernel = Apps and system settings stay as they are.
update-recovery-note =
    If you can’t open Settings, turn on the power while holding the { $key ->
        [volume-up] volume up
       *[volume-down] volume down
    } key to roll back from the recovery screen.
update-rollback-confirm = Roll Back

# Restart
update-restart-updates = Restart to finish
update-restart-kernel = Restart to switch kernels
update-restart-rollback = Restart to finish rolling back
update-restart-rollback-note = Apps you install and system settings you change before then will be lost.
update-restart = Restart…
update-restart-title = Restart now?
update-restart-confirm = Restart

# Automatic checks
update-automatic = Check for updates automatically
update-automatic-description = Checks once a day and notifies you about new updates.

# Times. Date and time formats are glib (strftime) patterns
update-when = { $day } at { $time }
update-today = today
update-yesterday = yesterday
update-day-format = %b %-d
update-day-year-format = %b %-d, %Y
update-time-format-12h = %-I:%M %p
update-time-format-24h = %H:%M

# Why something failed
update-failure-network = Check your internet connection.
update-failure-lock = Another program is installing packages. Try again when it finishes.
update-failure-space = There isn’t enough storage.
update-failure-free-space = { $size } more storage is needed.
update-failure-battery = The battery is below { $percent }%. Connect the charger and try again.
update-failure-mismatch = The packages in the repository don’t match each other yet. Check again later.
update-failure-corrupt = A downloaded package is damaged. Try again.
update-failure-service = The update service (PackageKit) was not found.
update-failure-not-authorized = Only administrators can do this.
update-failure-pending = The system was already rolled back. Restart first.
update-failure-kernel-gone = The previous kernel has changed in the meantime. Check again.
update-failure-details = Error: { $error }
update-rollback-error = Couldn’t roll back. { $reason }
update-previous-kernel-error = Couldn’t switch kernels. { $reason }
update-restart-error = Couldn’t restart: { $error }
