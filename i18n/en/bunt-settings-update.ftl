# SPDX-FileCopyrightText: 2026 buntOS contributors
# SPDX-License-Identifier: GPL-3.0-or-later

## Software Update page (settings/src/pages/update.rs)

page-update = Software Update
page-update-keywords = update upgrade new version security patch kernel rollback restore

# Top: current state
update-checking = Checking for updates…
update-available = Updates are available
update-none = Your system is up to date
update-last-check = Last checked: { $when }
update-check = Check Now
update-check-failed = Couldn’t check for updates
update-install-failed = Couldn’t install the updates
update-kernel-install-failed = Couldn’t install the kernel
update-retry = Try Again

# In progress
update-preparing = Preparing to install…
update-waiting = Waiting for another installation to finish…
update-authorizing = Waiting for administrator authentication…
update-downloading = Downloading…
update-installing = Installing…
update-progress-size = { $percent }% of { $size }
update-progress-percent = { $percent }%
update-keep-power = Don’t turn off the power until this finishes.

# Updates group
update-group = Updates
update-buntos-description = Shell, System Settings, AI agents · Version { $version }
update-packages = { $count ->
    [one] 1 package
   *[other] { $count } packages
}
update-packages-security = { $count ->
    [one] Includes 1 security update
   *[other] Includes { $count } security updates
}
update-size = { $size } to download
update-details = Details…
update-now = Update Now
update-broken = The packages in the repository don’t match each other yet, and updating now would remove buntOS. Check again in a few days.
update-details-title = Packages to Update
update-details-security = Security
update-details-removals = Packages to Remove
update-removals-title = { $count ->
    [one] Updating removes 1 package
   *[other] Updating removes { $count } packages
}
update-removals-confirm = Update

# Kernel group
update-kernel-group = Kernel
update-kernel = Kernel #{ $build }
update-kernel-current = Current kernel: #{ $build }
update-kernel-install = Install…
update-kernel-title = Install Kernel #{ $build }
update-kernel-description = If the new kernel doesn’t start, turn off the power, turn it on while holding the volume down key, and choose “이전 커널로 켜기” (start with the previous kernel).
update-kernel-confirm = Install

# Roll back group
update-rollback-group = Roll Back
update-point = Restore point from { $when }
update-point-changes = Changed since then: { $list }
update-point-no-kernel = The kernel from that time is gone, so this point can’t be restored.
update-rollback = Roll Back…
update-change-buntos = buntOS updated
update-change-kernel = kernel #{ $build }
update-change-upgraded = { $count ->
    [one] 1 package updated
   *[other] { $count } packages updated
}
update-change-installed-names = { $names } installed
update-change-installed-count = { $count ->
    [one] 1 package installed
   *[other] { $count } packages installed
}
update-change-removed-names = { $names } removed
update-change-removed-count = { $count ->
    [one] 1 package removed
   *[other] { $count } packages removed
}
update-list-separator = { ", " }
update-previous-kernel = Previous kernel #{ $build }
update-previous-kernel-use = Use This Kernel…
update-recovery-note = If you can’t open Settings, turn on the power while holding the volume down key. You can also roll back from the recovery screen.
update-rollback-title = Roll back to { $when }?
update-rollback-home-apart = Apps and packages installed or updated since then, and changes to system settings, will be lost. Your files and accounts stay as they are.
update-rollback-home-inside = Apps and packages installed or updated since then, and changes to system settings, will be lost. Your files and accounts also go back to that time.
update-rollback-kernel = The kernel also changes to the previous one (#{ $build }).
update-rollback-confirm = Roll Back
update-previous-kernel-title = Switch to the previous kernel (#{ $build })?
update-previous-kernel-keeps = The current kernel (#{ $build }) is kept as the previous one.
update-previous-kernel-confirm = Switch

# Restart
update-restart-updates = Restart to finish updating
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
