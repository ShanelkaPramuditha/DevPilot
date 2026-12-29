# DevPilot

A Windows app for developers who work with Linux distributions in WSL.

## Language

### Storage

**Disk file**:
The file on a Windows drive that holds everything of one WSL 2 distribution.
_Avoid_: VHD, VHDX, image, virtual disk

**Reclaimable space**:
The part of a **disk file** that no file in the distribution uses, and that Windows does not get back by itself.
_Avoid_: Wasted space, free space (that is what a drive or distribution still has room for)

**Shrink**:
To give the **reclaimable space** of a **disk file** back to Windows. Nothing in the distribution is deleted.
_Avoid_: Compact, optimize, clean up

**Sparse disk**:
A **disk file** that gives freed space back to Windows by itself.

**Clean up**:
To delete caches and old files that nothing needs, in Windows or in a distribution. In a distribution this makes more **reclaimable space**; only **shrinking** gives it back to Windows.
_Avoid_: Purge, optimize, shrink

**Explore**:
To look at what fills a drive, a folder or a distribution, by the space it takes there.
_Avoid_: Analyze, browse
