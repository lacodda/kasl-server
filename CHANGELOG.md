# Changelog

All notable changes to this project are documented in this file.

## [0.39.0] - 2026-12-31

### Bug Fixes
- Name sign-ins and alerts in the manifest
- Leave a day open long enough at any hour

### Build
- Link the Linux archives statically

### CI
- Say once how the web UI is built for a binary

### Dependencies
- Dowel-ui 1.6.1 with its copies, lucide-react 1.98
- Take the patch releases of the week

### Documentation
- Lead from an empty machine to the first day on screen
- Shorten what the README says of pay and add llms.txt

### Features
- Switch an account off on the day its leaving comes
- Exchange keys a quantum computer does not give away
- Let an agent take a day back and read the calendar
- Show the line's opening screen while the page loads
- Slow down guesses and refuse changes from other pages
- Keep an alpha away from latest and a team's stand
- Open on the team for whoever has no days of their own

### Refactoring
- Keep dates and moments in types of our own, over jiff
- Step days by a length of time in both directions

### Style
- Keep the crate's own imports in one group

### Testing
- Hold /api/v1 to what it promises
- Do not read a rate out of a timestamp
- Give days to one account, not to every one

## [0.38.1] - 2026-12-30

### Bug Fixes
- Let the demo employee change their take-home

## [0.38.0] - 2026-12-30

### CI
- Run every database test even after one fails

### Dependencies
- Take the week's updates

### Features
- Tell a person when their pay terms change
- Add a base currency, exchange rates and own currencies
- Read your own pay by the month, and with a token

### Testing
- Read the accruals with the installation's currencies
- Read the audit log's details by their name
- Expect ordinary time and overtime in every total

## [0.37.0] - 2026-12-11

### Bug Fixes
- Start the pay periods where the history starts
- Call an entry replaced, not corrected, once withdrawn

### Build
- Override css-what for three advisories

### Dependencies
- Take the week's updates, hold typescript and rusqlite

### Features
- Serve the web UI compressed
- Read and change the team's pay at once
- Give the team's pay its screens

### style
- Box the largest change of terms, copy the overtime rules

## [0.36.0] - 2026-12-08

### Build
- Take serde_json 1.0.157 for three advisories

### Features
- Put everybody's pay behind a finance privilege

## [0.35.0] - 2026-12-04

### Bug Fixes
- Group the pay period lock key's digits evenly
- Fetch My day as its own file, asked for at once

### Build
- Move off the yanked pin-project-lite 0.2.18

### Dependencies
- Take the week's updates, hold typescript at 6

### Features
- Record bonuses and deductions and close pay periods

## [0.34.0] - 2026-11-30

### Bug Fixes
- Keep doc comments and a test lint-clean

### Features
- Prorate salaries by a dated norm and price piecework

## [0.33.1] - 2026-11-23

### Bug Fixes
- Ask for the server's health again until it answers
- Print the month as a report on landscape sheets

### Build
- Take dowel-ui 1.1 and stand buttons on its control rows

### CI
- Let the ci job wait for the frontend job too

### Dependencies
- Take the week's updates, raise rusqlite to 0.43

### Performance
- Fetch each screen the first time it is opened

## [0.33.0] - 2026-11-14

### Bug Fixes
- Read a lone copy of the agent's database, never a -wal beside it
- Type the translator as i18next's own, and lint tools/ as Node

### Build
- Take astro past two advisories
- Take dowel-ui 1.0 and draw the median with its Baseline
- Draw the mark's rasters with lyrn assets

### CI
- Audit crates, packages and licenses on every push and weekly
- Write the publish example tag as the shape vX.Y.Z
- Release from release.toml and move the stand with turnout

### Dependencies
- Take the week's updates, hold typescript at 6 and rusqlite at 0.39

### Features
- Upgrade an installation with one script

## [0.32.0] - 2026-11-10

### Bug Fixes
- Leave weeks with leave out of the comparisons
- Measure overwork by the day's figure under coarse
- Stop promptly on SIGTERM
- Tell an unreachable server from a signed-out session
- Re-add the fields and the date picker from dowel 0.40

### Features
- Accrue hourly and daily pay with overtime


## [0.31.0] - 2026-10-31

### Features
- Record how a person is paid, version by version

## [0.30.0] - 2026-10-26

### Dependencies
- Take the week's updates, hold typescript at 6

### Documentation
- Watch the server with Prometheus

### Features
- Report the server's health to Prometheus
- Issue a metrics token with the scrape job to paste

## [0.29.0] - 2026-10-20

### Documentation
- Describe the BI API and a Grafana dashboard built on it

### Features
- Read the team's hours from a dashboard tool with a read token
- Issue and revoke read tokens from the export menu

## [0.28.0] - 2026-10-15

### Bug Fixes
- Rest on the holiday and work the transferred Saturday

### Dependencies
- Take the week's updates, hold typescript at 6

### Documentation
- Describe the timesheet and the report deadline
- Say the status in one short paragraph

### Features
- Answer a month date by date, and file it as a grid
- File reports in time, two late, one forgotten, and some leave
- Show the month as a timesheet, its reports and its shape

## [0.27.1] - 2026-10-11

### Bug Fixes
- Carry the mark on the executable, the sites and their unfurls
- Strand the last day worked, not yesterday's date

### Documentation
- Show a manager's week on the demo team

## [0.27.0] - 2026-10-10

### Bug Fixes
- Count a period's hours the way its days do

### Features
- Download a range of hours as a workbook or CSV
- Answer the part of the norm that has come due
- Show a day, a week or a month, and compare it

## [0.26.0] - 2026-10-06

### Dependencies
- Take the week's updates, hold typescript at 6

### Features
- Report a finished day, and let a manager approve it
- Report a day, and answer reports from the week and the dashboard
- Approve days, with some waiting and one sent back

### Testing
- Drop each test database before its runtime goes away
- Hold the queue to the newest report of a day that still stands

## [0.25.0] - 2026-09-30

### Features
- Let a manager write on a day and tell the person
- Read, write and withdraw notes on a day
- Write notes, and generate the team again on every upgrade

## [0.24.1] - 2026-09-25

### Bug Fixes
- Tell the alerts already standing at the upgrade

### Build
- Rebuild when a migration is added

## [0.24.0] - 2026-09-25

### Bug Fixes
- Restore every setting and every id counter

### Dependencies
- Take the week's updates, hold typescript at 6

### Features
- Tell the employee what the server told their manager
- Show what the server told you, behind a bell

## [0.23.1] - 2026-09-23

### Bug Fixes
- Pass every variable in .env to the server

## [0.23.0] - 2026-09-23

### Documentation
- Connect a chat, read the payload, check the signature

### Features
- Tell a chat what the server noticed, as it notices it
- Show where the alerts go, and send a test

## [0.22.2] - 2026-09-19

### Bug Fixes
- Generate the team again when its history stops reaching today

## [0.22.1] - 2026-09-19

### Bug Fixes
- Say an unbounded span in a unit a reader converts

### Documentation
- Cut 0.22.1

## [0.22.0] - 2026-09-19

### Bug Fixes
- Carry every table in the schema, and prove it

### Documentation
- Document the feed, the rules and the thresholds
- Cut 0.22.0

### Features
- Notice a quiet agent, a long day and an open day
- Put what needs attention above what is worth a look
- Show all three alert rules on the fictional team

## [0.21.1] - 2026-09-18

### Bug Fixes
- Give an upgraded demo its calendar and its part-time rate

### Documentation
- Cut 0.21.1

## [0.21.0] - 2026-09-18

### Bug Fixes
- Point the environment check at the file the table moved to
- Count the norm over the people this server measures
- Say that the day's kind is stored too
- Keep days worked and days away apart

### Dependencies
- Take the week's updates and hold typescript at 6

### Documentation
- Give kasl-server a documentation site and a shopfront readme
- Use the line's license line
- Name the calendar, and stop saying kasl cannot send
- Cut 0.21.0
- Cut 0.21.0

### Features
- Give the server a production calendar and a norm
- Let a day say it was not worked
- Answer hours against what was asked for
- Show the week against its norm

## [0.20.0] - 2026-09-17

### Bug Fixes
- Take the scale from the theme, not from the accent
- Put the median line where the median is

### Build
- Take dowel 0.24 and its chart primitives

### Documentation
- Cut 0.20.0

### Features
- Make every screen work on a phone

### Refactoring
- Leave the geometry to the components that draw it

## [0.19.2] - 2026-09-17

### Dependencies
- Take dowel-ui 0.15.0

### Documentation
- Say which kasl works with which server
- Cut 0.19.2

### Refactoring
- Move onto the dowel design system

## [0.19.1] - 2026-09-01

### Bug Fixes
- Give the trend bars a height they can be a percentage of

### Documentation
- Cut 0.19.1

## [0.19.0] - 2026-09-01

### Bug Fixes
- Find a decline by its level, not by a run of falls
- Say "last week" about the window's last week

### Documentation
- Describe the signals and cut 0.19.0
- Cut 0.19.0

### Features
- Say which people are worth a look
- Put the signals where the manager already looks

## [0.18.0] - 2026-09-01

### Documentation
- Describe the month grid and cut 0.18.0
- Cut 0.18.0

### Features
- Answer the team month a day at a time
- Draw the month as a grid

## [0.17.1] - 2026-08-30

### Bug Fixes
- Give a demo seeded before the pulse existed one

### Documentation
- Cut 0.17.1

## [0.17.0] - 2026-08-30

### Documentation
- Describe the pulse and cut 0.17.0
- Cut 0.17.0

### Features
- Let an agent report what its person is doing now
- Show who is working now on the dashboard
- Put every live status on the fictional team

## [0.16.0] - 2026-08-29

### Documentation
- Cut 0.16.0

### Features
- Seed a fictional team on an empty database
- Label a demo and offer its accounts on the login screen

## [0.14.1] - 2026-08-28

### Documentation
- Cut 0.14.1

### Features
- Tell an agent whose token it holds

## [0.14.0] - 2026-08-28

### Bug Fixes
- Keep logs off the backup's stdout

### Documentation
- Cut 0.14.0
- Include the stdout fix in 0.14.0

### Features
- Back the installation up and restore it
- Create an administrator on a first run and print it once
- Publish the image and document installing from it

## [0.13.0] - 2026-08-28

### Dependencies
- Update the toolchain and dependencies

### Documentation
- Cut 0.13.0

### Features
- The team's hours and a drill-down into one person
- The manager's dashboard, with a drill-down into a week

## [0.12.0] - 2026-08-28

### Documentation
- Cut 0.12.0

### Features
- Read your own days over GET /me/days
- The employee's own week, with the day timeline

### Testing
- Sweep test databases abandoned by interrupted runs

## [0.11.2] - 2026-08-27

### Bug Fixes
- Allow the generated web UI in the published package

### Documentation
- Cut 0.11.2

## [0.11.1] - 2026-08-27

### Bug Fixes
- Drop the frontend's dependencies before packaging

### Documentation
- Cut 0.11.1

## [0.11.0] - 2026-08-27

### Bug Fixes
- Build the web UI wherever the binary is built

### Documentation
- Cut 0.11.0

### Features
- Serve a web UI from the same binary, starting with signing in

## [0.10.0] - 2026-08-26

### Documentation
- Cut 0.10.0
- Refresh the transcripts for 0.10.0

### Features
- Say what the server keeps about a person, and enforce it

## [0.9.0] - 2026-08-22

### Bug Fixes
- Drop a unit test that compared two constants

### Documentation
- Describe the audit log and record what it does not keep
- Cut 0.9.0

### Features
- Record who did what, and let an administrator read it

## [0.8.0] - 2026-08-21

### Breaking Changes
- For a manager, GET /api/v1/users now returns only the departments they run plus themselves, where it previously returned the whole company. Administrators and agents are unaffected. See ADR 0009 for the migration path: none is needed for a client that does not assume a company-wide list.

### Dependencies
- Update the toolchain and dependencies

### Documentation
- Describe departments and record the visibility rules
- Cut 0.8.0, and stop hiding breaking commits from their group

### Features
- Give a manager a boundary to be in charge of

## [0.7.0] - 2026-08-20

### Documentation
- Describe managing the team, and record what a manager may do
- Cut 0.7.0

### Features
- Manage people and issue agent tokens

## [0.6.0] - 2026-08-19

### Documentation
- Describe signing in, and record why sessions are rows
- Cut 0.6.0

### Features
- Sign people in with server-side sessions

## [0.5.0] - 2026-08-17

### CI
- Run the whole suite against PostgreSQL, not a list of test files

### Documentation
- Document the import and refresh the transcript for 0.5.0
- Cut 0.5.0

### Features
- Bring an employee's local kasl history onto the server
- Bound an import by date, and document the whole thing

## [0.4.0] - 2026-08-17

### Documentation
- Describe backfill, deletions and which failures to retry
- Cut 0.4.0

### Features
- Let an agent declare a day's task list complete
- Accept a backlog of days on POST /api/v1/days/batch

## [0.3.1] - 2026-08-14

### Documentation
- Explain how to run a stand
- Refresh the transcript for 0.3.1
- Cut 0.3.1
- Render breaking changes as their own section

### Features
- Containerize the server and stage what a stand needs

## [0.3.0] - 2026-08-14

### CI
- Run the ingest tests against PostgreSQL too

### Documentation
- Match the published 0.2.0 release notes
- Document the ingest endpoint and the rules behind it

### Features
- Authenticate agents by bearer token
- Accept days from agents on POST /api/v1/days

### Refactoring
- Expose the server as a library

## [0.2.0] - 2026-08-14

### CI
- Restore the publish tag trigger
- Run the schema tests against a real PostgreSQL

### Dependencies
- Update the toolchain and dependencies

### Documentation
- Record the schema and how it differs from the agent
- Cut 0.2.0
- Separate releases in the generated file
- Drop the forward reference to an unwritten record

### Features
- Add the core schema for people, days, tasks and reports
- Log the schema version on startup and free port 5432

## [0.1.0] - 2026-08-13

### CI
- Add the tag-driven release and crates.io publish workflows
- Hold the publish tag trigger until trusted publishing exists

### Documentation
- Adopt the kilna frontend stack
- Document the v0.1.0 foundation with a live transcript
- Cut 0.1.0

### Features
- Bootstrap the axum server with /health on PostgreSQL

### Testing
- Guard README consistency before release

