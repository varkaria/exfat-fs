use super::DirEntry;
use crate::{
    boot_sector::BootSector, cluster::reader::ClusterChainReader, disk::ReadOffset,
    error::EntryReaderError,
};

/// Directory Entry Reader
pub(crate) struct DirEntryReader<O, B> {
    cluster_reader: ClusterChainReader<O, B>,
    index: usize,
}

impl<O, B> From<ClusterChainReader<O, B>> for DirEntryReader<O, B> {
    fn from(value: ClusterChainReader<O, B>) -> Self {
        DirEntryReader {
            cluster_reader: value,
            index: 0,
        }
    }
}

impl<O: ReadOffset, B: AsRef<BootSector>> DirEntryReader<O, B> {
    pub(crate) fn read(&mut self) -> Result<DirEntry, EntryReaderError<O>> {
        // A directory that fills its whole allocation has no end-of-directory
        // entry, so reaching the end of the chain ends the directory.
        if self.cluster_reader.stream_position() == self.cluster_reader.data_length() {
            return DirEntry::try_from([0u8; 32]).map_err(|err| err.into());
        }

        // Get current cluster and entry index.
        let cluster = self.cluster_reader.current().unwrap_or_default();
        let index = self.index;

        // Read directory entry.
        let mut entry = [0u8; 32];

        if let Err(e) = self.cluster_reader.read_exact(&mut entry) {
            return Err(EntryReaderError::ReadFailed(index, cluster, e));
        }

        // Update entry index
        if self.cluster_reader.current() != Some(cluster) {
            self.index = 0;
        } else {
            self.index += 1;
        }

        DirEntry::try_from(entry).map_err(|err| err.into())
    }
}

#[cfg(test)]
mod tests {
    use alloc::{sync::Arc, vec, vec::Vec};
    use bytemuck::Zeroable;

    use super::DirEntryReader;
    use crate::{boot_sector::BootSector, cluster::reader::ClusterChainReader, disk::ReadOffset};

    const CLUSTER: usize = 512;
    const DELETED_FILE: u8 = 0x05;

    #[derive(Debug)]
    struct Mem(Vec<u8>);

    impl ReadOffset for Mem {
        type Err = std::io::Error;

        fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, Self::Err> {
            let start = (offset as usize).min(self.0.len());
            let n = buffer.len().min(self.0.len() - start);
            buffer[..n].copy_from_slice(&self.0[start..start + n]);
            Ok(n)
        }
    }

    fn boot() -> BootSector {
        let mut boot = BootSector::zeroed();
        boot.bytes_per_sector_shift = 9;
        boot.sectors_per_cluster_shift = 0;
        boot.cluster_heap_offset = 1;
        boot.cluster_count = 4;
        boot.first_cluster_of_root_directory = 2;
        boot
    }

    fn fill_cluster(disk: &mut [u8], cluster: u32, entries: usize) {
        let start = CLUSTER * (cluster as usize - 1);
        for i in 0..entries {
            disk[start + i * 32] = DELETED_FILE;
        }
    }

    fn reader(disk: Vec<u8>, chain: Vec<u32>) -> DirEntryReader<Mem, Arc<BootSector>> {
        let len = (chain.len() * CLUSTER) as u64;
        DirEntryReader::from(ClusterChainReader::from_parts(
            Arc::new(boot()),
            chain,
            len,
            Mem(disk),
        ))
    }

    #[test]
    fn full_single_cluster_ends_cleanly() {
        let mut disk = vec![0u8; CLUSTER * 6];
        fill_cluster(&mut disk, 2, 16);
        let mut reader = reader(disk, vec![2]);

        for _ in 0..16 {
            assert!(reader.read().unwrap().unused());
        }
        for _ in 0..2 {
            assert_eq!(reader.read().unwrap().entry_type(), 0x00);
        }
    }

    #[test]
    fn full_multi_cluster_ends_cleanly() {
        let mut disk = vec![0u8; CLUSTER * 6];
        fill_cluster(&mut disk, 2, 16);
        fill_cluster(&mut disk, 4, 16);
        let mut reader = reader(disk, vec![2, 4]);

        for _ in 0..32 {
            assert!(reader.read().unwrap().unused());
        }
        assert_eq!(reader.read().unwrap().entry_type(), 0x00);
    }

    #[test]
    fn explicit_end_marker_still_returned() {
        let mut disk = vec![0u8; CLUSTER * 6];
        fill_cluster(&mut disk, 2, 3);
        let mut reader = reader(disk, vec![2]);

        for _ in 0..3 {
            assert!(reader.read().unwrap().unused());
        }
        assert_eq!(reader.read().unwrap().entry_type(), 0x00);
    }
}
