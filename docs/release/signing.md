# Signing the Windows programs

The programs of a release are not signed. What that means for users:

- The one-line installation works without a question, because files that `curl.exe` downloads do not carry the mark of the web.
- Somebody who downloads the archive with a browser and starts `scepter.exe` can see "Windows protected your PC" (SmartScreen). *More info > Run anyway* starts it.
- Some virus scanners look longer at programs that nobody has signed. Scepter does not compress its programs with UPX or the like, which makes it worse.

A signature needs a certificate in somebody's name, so it cannot be set up by the build alone. These are the ways, for the person who owns the project:

## SignPath Foundation (free for open source)

1. Read the conditions at <https://signpath.org>: an open source license, a public repository, builds on a server, and a page that says who may approve a signature.
2. Apply with the address of the repository. The certificate is in the name of SignPath Foundation, not of the project.
3. After the approval, connect the GitHub repository in SignPath and make a project with an artifact configuration for `scepter.exe` and `scepter-lsp.exe`.
4. Store the token as a secret of the repository, `SIGNPATH_API_TOKEN`.
5. In `.github/workflows/release.yml`, in the job `package` for `windows-x64`, between *Build* and *Package*: upload both programs as an artifact, let SignPath's action sign them, and put them back into the folder that `tools/package.py`
   reads. The programs have to be signed before they are packed, and the checksum is made after that.

## Azure Artifact Signing (formerly Trusted Signing; paid monthly)

It needs an Azure subscription and a check of identity, and is not available to individuals in every country. The place in the workflow is the same.

## What is prepared

The Windows programs are built and packed in different steps, so that a signature fits in between. Nothing else in the build knows about it.
